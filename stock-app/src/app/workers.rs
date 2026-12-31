//! 各路单独计时，锁内仅复制配置或自选列表，数据库和导出不占用取数线程。
use super::inbox::WorkerInbox;
use super::*;
use tokio::time::{sleep, timeout};

pub(super) struct Shared {
    pub codes: Mutex<Arc<Vec<String>>>,
    pub settings: Mutex<Arc<AppConfig>>,
    pub stop: AtomicBool,
    pub inbox: WorkerInbox,
}

impl Shared {
    fn config(&self) -> Arc<AppConfig> {
        self.settings.lock().unwrap().clone()
    }
    fn list(&self) -> Arc<Vec<String>> {
        self.codes.lock().unwrap().clone()
    }
    fn running(&self) -> bool {
        !self.stop.load(Ordering::Relaxed)
    }
}

/// 暗盘/广度在两次成功抓取之间分片等待；休市闸门关闭或程序停止时立即退出等待，
/// 交给外层每拍检查，开市后至多一秒恢复，不会把整段冷却睡过开盘。
/// 休市补取的节奏：闸门关闭期间，列表未补过、非空且距上次尝试超过间隔才补一次。
fn should_catchup(caught: bool, empty: bool, cooled: bool) -> bool {
    !caught && !empty && cooled
}

fn should_wait_cooldown(
    running: bool,
    polling: bool,
    elapsed: Duration,
    cooldown: Duration,
) -> bool {
    running && polling && elapsed < cooldown
}

async fn quotes(shared: &Shared) {
    let mut previous = None::<(Instant, Arc<Vec<String>>)>;
    // 休市补取：闸门关闭期间，首次启动或自选变化后补一次取数，
    // 让界面直接显示最新收盘行情而不是「等待」；取数成功前每 30 秒重试。
    let mut catchup_list = None::<Arc<Vec<String>>>;
    let mut catchup_at = None::<Instant>;
    let empty = DarkIndex::new();
    let mut was_polling = true;
    // 封单预警在取数线程逐拍评估，展示快照才允许合并；否则 UI 忙时会
    // 跳过封单骤减的中间样本，漏掉必须逐条投递的提醒事件。
    let mut tracker = SealAlertTracker::new(shared.config().seal_alert_config());
    let mut tracked = Arc::new(Vec::new());
    while shared.running() {
        // 休市满 10 分钟（或节假日/开盘前）停止行情请求；开市后自动继续。
        let polling = super::polling::should_poll_market_now();
        if polling != was_polling {
            was_polling = polling;
            crate::trace_log(if polling {
                "market poll: resumed"
            } else {
                "market poll: paused after market close"
            });
        }
        let list = shared.list();
        if !polling {
            // 首次启动或自选变化后补一次取数；成功前每 30 秒重试一次。
            let caught = catchup_list
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(old, &list));
            let cooled = catchup_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(30));
            if should_catchup(caught, list.is_empty(), cooled) {
                let snapshot = timeout(Duration::from_secs(12), fetch(&list, &empty))
                    .await
                    .unwrap_or_default();
                if snapshot.rows.is_empty() {
                    crate::trace_log("休市补取行情失败，30 秒后重试");
                } else {
                    crate::trace_log(&format!("休市补取行情成功：{} 只", snapshot.rows.len()));
                    shared
                        .inbox
                        .publish_quotes(list.clone(), Instant::now(), snapshot.rows);
                    catchup_list = Some(list.clone());
                }
                catchup_at = Some(Instant::now());
            }
            sleep(Duration::from_secs(1)).await;
            continue;
        }
        let settings = shared.config();
        let interval = Duration::from_secs(settings.refresh_secs);
        sync_tracker(&mut tracker, &settings);
        if !Arc::ptr_eq(&tracked, &list) {
            for code in tracked.iter() {
                if !list.contains(code) {
                    tracker.reset(Some(code));
                }
            }
            tracked = Arc::clone(&list);
        }
        if previous
            .as_ref()
            .is_some_and(|(start, old)| Arc::ptr_eq(old, &list) && start.elapsed() < interval)
        {
            sleep(Duration::from_millis(100)).await;
            continue;
        }
        previous = Some((Instant::now(), list.clone()));
        if list.is_empty() {
            continue;
        }
        let snapshot = timeout(Duration::from_secs(12), fetch(&list, &empty))
            .await
            .unwrap_or_default();
        let at = Instant::now();
        let ts = stock_core::now_naive();
        let mut alerts = Vec::new();
        for row in &snapshot.rows {
            if !row.now.is_finite() || row.now <= 0.0 {
                continue;
            }
            alerts.extend(tracker.update(
                &row.code,
                &row.name_text,
                row.seal_kind,
                row.seal_volume,
                row.now,
                row.cum_vol,
                ts,
            ));
        }
        shared.inbox.push_alerts(alerts);
        shared.inbox.publish_quotes(list.clone(), at, snapshot.rows);
        catchup_list = Some(list);
    }
}

async fn dark(shared: &Shared) {
    // 休市补取：启动后闸门仍关闭时也取一次最新暗盘；成功前每 60 秒重试。
    let mut catchup_done = false;
    let mut catchup_at = None::<Instant>;
    while shared.running() {
        if !super::polling::should_poll_market_now() {
            let cooled = catchup_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(60));
            if should_catchup(catchup_done, false, cooled) {
                let (index, date, note) = timeout(
                    Duration::from_secs(DARK_FETCH_TIMEOUT_SECS),
                    fetch_dark_index_for_display(),
                )
                .await
                .unwrap_or_default();
                let retry = index.is_empty();
                let fallback = note.is_some()
                    && date != stock_core::recent_trade_dates_now(1).first().cloned();
                shared.inbox.publish_dark(index, retry || fallback);
                catchup_done = !retry;
                catchup_at = Some(Instant::now());
            }
            sleep(Duration::from_secs(1)).await;
            continue;
        }
        let (index, date, note) = timeout(
            Duration::from_secs(DARK_FETCH_TIMEOUT_SECS),
            fetch_dark_index_for_display(),
        )
        .await
        .unwrap_or_default();
        let retry = index.is_empty();
        let fallback =
            note.is_some() && date != stock_core::recent_trade_dates_now(1).first().cloned();
        shared.inbox.publish_dark(index, retry || fallback);
        catchup_done = !retry;
        let start = Instant::now();
        let cooldown = Duration::from_secs(if retry { 60 } else { shared.config().dark_secs });
        while should_wait_cooldown(
            shared.running(),
            super::polling::should_poll_market_now(),
            start.elapsed(),
            cooldown,
        ) {
            sleep(Duration::from_secs(1)).await;
        }
    }
}

async fn breadth(shared: &Shared) {
    let (write, rx) = std::sync::mpsc::sync_channel::<Vec<StockRecord>>(1);
    let pinyin_path = shared.config().resolve_pinyin_db_path();
    std::thread::spawn(move || {
        let pinyin = stock_core::import_pinyin_from(pinyin_path);
        while let Ok(mut records) = rx.recv() {
            let _ = stock_core::apply_pinyin(&mut records, &pinyin);
            match StockStore::open(config::data_dir().join("stocks.db")) {
                Ok(store) => {
                    if let Err(e) = store.upsert_stocks(&records) {
                        crate::trace_log(&format!("股票目录写入失败 {e}"));
                    }
                }
                Err(e) => crate::trace_log(&format!("股票目录打开失败 {e}")),
            }
        }
    });
    // 休市补取：启动后闸门仍关闭时也取一次全市场目录与涨跌家数（顺带回填拼音库）；
    // 成功前每 60 秒重试。
    let mut catchup_done = false;
    let mut catchup_at = None::<Instant>;
    while shared.running() {
        if !super::polling::should_poll_market_now() {
            let cooled = catchup_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(60));
            if should_catchup(catchup_done, false, cooled) {
                if let Ok(Some((stats, records))) =
                    timeout(Duration::from_secs(45), fetch_breadth()).await
                {
                    if stats.total > 0 {
                        shared.inbox.publish_breadth(stats);
                    }
                    if !records.is_empty() {
                        let _ = write.try_send(records);
                    }
                    catchup_done = stats.total > 0;
                }
                catchup_at = Some(Instant::now());
            }
            sleep(Duration::from_secs(1)).await;
            continue;
        }
        let start = Instant::now();
        if let Ok(Some((stats, records))) = timeout(Duration::from_secs(45), fetch_breadth()).await
        {
            if stats.total > 0 {
                shared.inbox.publish_breadth(stats);
                catchup_done = true;
            }
            if !records.is_empty() {
                let _ = write.try_send(records);
            }
        }
        let cooldown = Duration::from_secs(shared.config().breadth_secs);
        while should_wait_cooldown(
            shared.running(),
            super::polling::should_poll_market_now(),
            start.elapsed(),
            cooldown,
        ) {
            sleep(Duration::from_secs(1)).await;
        }
    }
}

fn spawn_market(shared: Arc<Shared>) {
    let export = shared.clone();
    std::thread::spawn(move || {
        let mut driver = CloseExportDriver::new();
        while export.running() {
            driver.tick(&export.config(), &export.list());
            std::thread::sleep(Duration::from_secs(60));
        }
    });
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .enable_all()
            .build()
        else {
            crate::trace_log("行情后台启动失败");
            return;
        };
        rt.block_on(async {
            tokio::join!(quotes(&shared), dark(&shared), breadth(&shared));
        });
    });
}

fn record_indicator_desktop_alert(title: &str, body: &str) {
    #[cfg(windows)]
    crate::taskbar::show_seal_alert(title, body);
    #[cfg(not(windows))]
    let _ = (title, body);
}

/// 日线收盘后的增量观察：处理全部自选股中最近一个已完成交易日的摆点确认。
/// 盘中只用已收盘日线，重启或隔天打开也能补记一次；更早事件和未确认雏形不提醒。
async fn indicator_scan(shared: &Shared) {
    use stock_core::indicator_journal::IndicatorJournal;
    use stock_core::indicator_lab::{scan_divergences, LabRules};
    let now = chrono::Local::now();
    let codes: Vec<String> = shared
        .list()
        .iter()
        .filter(|code| {
            let c = code.to_ascii_lowercase();
            (c.starts_with("sh") || c.starts_with("sz") || c.starts_with("bj"))
                && !crate::model::is_index_code(&c)
        })
        .cloned()
        .collect();
    if codes.is_empty() {
        return;
    }
    let map = match timeout(
        Duration::from_secs(45),
        crate::model::fetch_daily_bars(&codes, 350),
    )
    .await
    {
        Ok(map) => map,
        Err(_) => {
            crate::trace_log("indicator scan: daily bars timeout");
            return;
        }
    };
    let missing: Vec<&str> = codes
        .iter()
        .filter(|code| {
            let pure = code
                .chars()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>();
            !map.contains_key(&pure) && !map.contains_key(code.as_str())
        })
        .map(String::as_str)
        .collect();
    if map.is_empty() {
        crate::trace_log("indicator scan: daily bars unavailable");
        return;
    }
    if !missing.is_empty() {
        crate::trace_log(&format!(
            "indicator scan: no daily bars for {}",
            missing.join(",")
        ));
    }
    let mut completed: std::collections::HashMap<String, Vec<easyquotation::KlineBar>> =
        std::collections::HashMap::new();
    for (key, bars) in map.iter() {
        let done = stock_core::quant_review::completed_daily_bars(bars).to_vec();
        if !done.is_empty() {
            completed.insert(key.clone(), done);
        }
    }
    let target_day = completed
        .values()
        .filter_map(|bars| bars.last().map(|bar| bar.date.clone()))
        .max();
    let Some(target_day) = target_day else {
        crate::trace_log("indicator scan: no completed daily bars");
        return;
    };
    let path = config::data_dir().join("indicator_lab.sqlite");
    let journal = match IndicatorJournal::open(&path) {
        Ok(j) => j,
        Err(e) => {
            crate::trace_log(&format!("indicator scan: open journal failed: {e}"));
            return;
        }
    };
    let names: std::collections::HashMap<String, String> =
        StockStore::open_read_only(config::data_dir().join("stocks.db"))
            .ok()
            .and_then(|s| s.all().ok())
            .map(|rows| rows.into_iter().map(|r| (r.code, r.name)).collect())
            .unwrap_or_default();
    let rules: LabRules = crate::indicator_lab::active_lab_rule().sanitize();
    let version = rules.version();
    let created = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let _ = journal.record_rule_version(
        &version,
        &serde_json::to_string(&rules).unwrap_or_default(),
        &created,
    );
    let code_count = codes.len();
    let mut confirmed_count = 0usize;
    let mut alert_count = 0usize;
    for code in codes {
        let pure: String = code
            .chars()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let Some(bars) = completed.get(&pure).or_else(|| completed.get(&code)) else {
            continue;
        };
        let Some(last) = bars.last() else { continue };
        if last.date != target_day {
            continue;
        }
        let signals = scan_divergences(bars, &rules);
        confirmed_count += signals
            .iter()
            .filter(|s| s.confirmed_index + 1 == bars.len())
            .count();
        let name = names
            .get(&code)
            .or_else(|| names.get(&pure))
            .map(String::as_str)
            .unwrap_or(code.as_str());
        for signal in signals
            .iter()
            .filter(|s| s.confirmed_index + 1 == bars.len())
        {
            let label = signal.kind.label();
            let title = format!("指标观察｜{name} {code}");
            let body=format!("日线{label}已确认。两个摆点日期 {} → {}，确认日 {}。可在设置 › 历史通知查看。仅为观察复盘，不是买卖建议。",signal.first_date,signal.second_date,signal.signal_date);
            match journal.record_once(&code, name, signal, &version, &created, &body) {
                Ok(true) => {
                    alert_count += 1;
                    record_indicator_desktop_alert(&title, &body);
                    crate::trace_log(&format!(
                        "indicator alert: {code} {label} {}",
                        signal.signal_date
                    ));
                }
                Ok(false) => {}
                Err(e) => crate::trace_log(&format!("indicator journal insert failed: {e}")),
            }
        }
    }
    crate::trace_log(&format!("indicator scan: {code_count} codes, target {target_day}, {confirmed_count} confirmed signals, {alert_count} new alerts"));
}

pub(super) fn spawn(shared: Arc<Shared>) {
    spawn_market(shared.clone());
    let indicator = shared;
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            crate::trace_log("indicator monitor runtime failed");
            return;
        };
        while indicator.running() {
            rt.block_on(indicator_scan(&indicator));
            let start = Instant::now();
            while indicator.running() && start.elapsed() < Duration::from_secs(600) {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catchup_only_for_uncaught_nonempty_list_when_cooled() {
        // 启动后闸门关闭：允许补取一次。
        assert!(should_catchup(false, false, true));
        // 已补过当前列表或列表为空：不再补取。
        assert!(!should_catchup(true, false, true));
        assert!(!should_catchup(false, true, true));
        // 距上次尝试不足间隔（取数失败后）：等下一轮再补。
        assert!(!should_catchup(false, false, false));
    }

    #[test]
    fn cooldown_yields_when_market_pauses_stops_or_time_expires() {
        let cooldown = Duration::from_secs(60);
        assert!(should_wait_cooldown(true, true, Duration::ZERO, cooldown));
        assert!(should_wait_cooldown(
            true,
            true,
            Duration::from_secs(59),
            cooldown
        ));
        assert!(!should_wait_cooldown(true, true, cooldown, cooldown));
        // 午休或收盘闸门关闭：即便冷却时间未到，也不能继续睡。
        assert!(!should_wait_cooldown(true, false, Duration::ZERO, cooldown));
        assert!(!should_wait_cooldown(false, true, Duration::ZERO, cooldown));
    }
}
