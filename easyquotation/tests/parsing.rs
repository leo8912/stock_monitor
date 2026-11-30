//! 各源解析器的离线夹具测试（不访问网络）。
//!
//! 夹具按各真实响应的格式手工构造；同步对拍验证见 tests/live_smoke.rs。

use std::collections::HashMap;

use easyquotation::boc::parse_boc;
use easyquotation::daykline::parse_daykline_response;
use easyquotation::hkquote::parse_hk_response;
use easyquotation::sina::parse_sina_response;
use easyquotation::tencent::parse_tencent_response;

// ---------------------------------------------------------------- 新浪

const SINA_SAMPLE: &str = "\
var hq_str_sh600000=\"浦发银行,11.000,10.960,10.980,11.050,10.740,10.970,10.980,2584885,284218687,180,10.970,100,10.980,20,10.990,6,11.000,12,11.010,294,10.960,1130,10.950,4230,10.940,1630,10.930,3000,10.920,2023-09-22,15:00:00,00,\"
var hq_str_sz000001=\"平安银行,10.700,10.710,10.680,10.720,10.680,10.690,10.700,69879379,746286973,1744,10.690,1680,10.700,1738,10.710,1409,10.720,2970,10.730,4866,10.700,4220,10.690,4534,10.680,3719,10.670,3473,10.660,2023-09-22,15:00:03,00,\"
var hq_str_sz000003=\"\"
";

#[test]
fn sina_parse_plain() {
    let map = parse_sina_response(SINA_SAMPLE, false);
    assert_eq!(map.len(), 2, "停牌空串记录应剔除");
    let pufa = map.get("600000").expect("应包含 600000");
    assert_eq!(pufa.name, "浦发银行");
    assert_eq!(pufa.open, 11.0);
    assert_eq!(pufa.close, 10.96);
    assert_eq!(pufa.now, 10.98);
    assert_eq!(pufa.high, 11.05);
    assert_eq!(pufa.low, 10.74);
    assert_eq!(pufa.turnover, 2_584_885);
    assert_eq!(pufa.volume, 284_218_687.0);
    assert_eq!(pufa.bid1, 10.97);
    assert_eq!(pufa.bid1_volume, 180);
    assert_eq!(pufa.ask1, 10.96);
    assert_eq!(pufa.ask1_volume, 294);
    assert_eq!(pufa.ask5, 10.92);
    assert_eq!(pufa.ask5_volume, 3000);
    assert_eq!(pufa.date, "2023-09-22");
    assert_eq!(pufa.time, "15:00:00");
}

#[test]
fn sina_parse_prefix() {
    let map = parse_sina_response(SINA_SAMPLE, true);
    assert!(map.contains_key("sh600000"));
    assert!(map.contains_key("sz000001"));
    assert_eq!(map.get("sh600000").unwrap().code, "sh600000");
}

// ---------------------------------------------------------------- 腾讯

/// 按 ~/ 一维字段构造腾讯行；index->value
fn tencent_row(extra: &[(usize, &str)]) -> String {
    let mut fields = vec![String::new(); 54];
    let base: Vec<(&str, &str)> = vec![
        ("0", "1"),
        ("1", "浦发银行"),
        ("2", "600000"),
        ("3", "10.980"),
        ("4", "10.960"),
        ("5", "11.000"),
        ("6", "2584885"),
        ("7", "258"),
        ("8", "2842"),
        ("9", "10.980"),
        ("10", "1800"),
        ("11", "10.990"),
        ("12", "1000"),
        ("13", "11.000"),
        ("14", "200"),
        ("15", "11.010"),
        ("16", "60"),
        ("17", "11.020"),
        ("18", "120"),
        ("19", "10.970"),
        ("20", "2940"),
        ("21", "10.960"),
        ("22", "11300"),
        ("23", "10.950"),
        ("24", "42300"),
        ("25", "10.940"),
        ("26", "16300"),
        ("27", "10.930"),
        ("28", "30000"),
        ("29", "10.970/46/18"),
        ("30", "20230922150000"),
        ("31", "0.020"),
        ("32", "0.18"),
        ("33", "11.050"),
        ("34", "10.740"),
        ("35", "10.980/258485/28421868"),
        ("36", "2584885"),
        ("37", "284218.687"),
        ("38", "0.27"),
        ("39", "5.09"),
        ("40", "0"),
        ("41", "11.050"),
        ("42", "10.740"),
        ("43", "2.16"),
        ("44", "20514240.000"),
        ("45", "20514240.000"),
        ("46", "0.51"),
        ("47", "12.060"),
        ("48", "9.860"),
        ("49", "0.94"),
        ("50", "1775"),
        ("51", "10.970"),
        ("52", "5.09"),
        ("53", "5.09"),
    ];
    for (i, v) in base {
        fields[i.parse::<usize>().unwrap()] = v.to_string();
    }
    for (i, v) in extra {
        fields[*i] = v.to_string();
    }
    format!("v_sh600000=\"{}\";", fields.join("~"))
}

#[test]
fn tencent_parse_plain() {
    let line = tencent_row(&[]);
    let map = parse_tencent_response(&line, false);
    let q = map.get("600000").expect("腾讯解析应包含 600000");
    assert_eq!(q.name, "浦发银行");
    assert_eq!(q.now, 10.98);
    assert_eq!(q.close, 10.96);
    assert_eq!(q.open, 11.0);
    assert_eq!(q.volume, 2_584_885.0 * 100.0);
    assert_eq!(q.bid_volume, 25_800);
    assert_eq!(q.bid1, 10.98);
    assert_eq!(q.bid1_volume, 180_000);
    assert_eq!(q.ask1_volume, 294_000);
    assert_eq!(q.ask5, 10.93);
    assert_eq!(q.datetime, "20230922150000");
    assert_eq!(q.change, 0.02);
    assert_eq!(q.change_pct, 0.18);
    assert_eq!(q.high, 11.05);
    assert_eq!(q.low, 10.74);
    assert_eq!(q.deal_volume, 258_488_500.0);
    assert!((q.turnover_amount - 2842186870.0).abs() < 1e-6);
    assert_eq!(q.turnover, Some(0.27));
    assert_eq!(q.pe, Some(5.09));
    assert_eq!(q.limit_up, 12.06);
    assert_eq!(q.limit_down, 9.86);
    assert_eq!(q.volume_ratio, Some(0.94));
    assert_eq!(q.order_diff, Some(1775.0));
    assert_eq!(q.avg_price, Some(10.97));
    assert_eq!(q.pe_dynamic, Some(5.09));
    assert_eq!(q.pe_static, Some(5.09));
}

#[test]
fn tencent_parse_prefix() {
    let map = parse_tencent_response(&tencent_row(&[]), true);
    assert!(map.contains_key("sh600000"), "prefix 模式键应为 sh600000");
}

#[test]
fn tencent_tolerates_dash_fields() {
    // 某些证券 key 字段为 "-"（如部分 ETF/新券）
    let line = tencent_row(&[(39, "N/A"), (44, "-"), (49, "-")]);
    let map = parse_tencent_response(&line, false);
    let q = map.get("600000").expect("核心字段仍在");
    assert_eq!(q.pe, None);
    assert_eq!(q.float_market_cap, None);
    assert_eq!(q.volume_ratio, None);
}

#[test]
fn tencent_drops_short_rows() {
    // <=49 个字段：直接跳过（Python 版一致）
    let line = "v_sh600000=\"1~浦发银行~600000~10.98~10.96~11.00\";";
    let map = parse_tencent_response(line, false);
    assert!(map.is_empty());
}

// ---------------------------------------------------------------- 港股

fn hk_row() -> String {
    let mut fields = vec![String::new(); 74];
    for (i, v) in [
        (0usize, "302"),
        (1, "腾讯控股"),
        (2, "00700"),
        (3, "380.200"),
        (4, "378.000"),
        (5, "376.600"),
        (6, "5426466"),
        (9, "380.200"),
        (19, "380.200"),
        (29, "166.00"),
        (30, "2024/04/09 15:59:59"),
        (31, "2.200"),
        (32, "0.582"),
        (33, "380.600"),
        (34, "375.800"),
        (35, "380.400"),
        (36, "6100"),
        (37, "2048436152.8"),
        (43, "1.27"),
        (44, "348700.90"),
        (45, "359750.70"),
        (48, "420.800"),
        (49, "262.400"),
        (51, "33.48"),
        (59, "0.06"),
        (60, "302"),
        (69, "920200.00"),
        (70, "923186.90"),
        (73, "378.970"),
    ] {
        fields[i] = v.to_string();
    }
    format!("v_r_hk00700=\"{}\"", fields.join("~"))
}

#[test]
fn hk_parse() {
    let map = parse_hk_response(&hk_row(), false);
    let q = map.get("00700").expect("键应为 00700");
    assert_eq!(q.name, "腾讯控股");
    assert_eq!(q.lot_size, 302.0);
    assert_eq!(q.price, 380.2);
    assert_eq!(q.last_price, 378.0);
    assert_eq!(q.open_price, 376.6);
    assert_eq!(q.amount, 5_426_466.0);
    assert_eq!(q.p_change, 2.2);
    assert_eq!(q.dtd, 0.582);
    assert_eq!(q.high, 380.6);
    assert_eq!(q.low, 375.8);
    assert_eq!(q.amount_yuan, 2_048_436_152.8);
    assert_eq!(q.date, "2024-04-09");
    assert_eq!(q.time, "15:59:59");
    assert_eq!(q.ma, 378.97);
}

// ---------------------------------------------------------------- 日 K 线

const DAYKLINE_SAMPLE: &str = "\
_var=kline_dayqfq={\"code\":0,\"msg\":\"\",\"data\":{\"hk00700\":{\"qfqday\":[[\"2024-04-09\",\"368.80\",\"371.20\",\"373.00\",\"367.00\",\"8400.00\",\"2076963\"],[\"2024-04-08\",\"368.60\",\"368.80\",\"372.60\",\"367.00\",\"7000.00\",\"1736978\"]],\"qt\":{}}}};
";

#[test]
fn daykline_parse() {
    let bars = parse_daykline_response(DAYKLINE_SAMPLE).expect("应有 K 线数据");
    assert_eq!(bars.len(), 2);
    assert_eq!(bars[0].date, "2024-04-09");
    assert_eq!(bars[0].open, 368.8);
    assert_eq!(bars[0].close, 371.2);
    assert_eq!(bars[0].high, 373.0);
    assert_eq!(bars[0].low, 367.0);
    assert_eq!(bars[0].volume, 8400.0);
    assert_eq!(bars[0].extra.len(), 1);
}

// ---------------------------------------------------------------- 中行汇率

#[test]
fn boc_parse() {
    let cells: Vec<String> = (0..60).map(|i| format!("cell{i}")).collect();
    let html = format!(
        "<table><tr>{}</tr></table>",
        cells
            .iter()
            .map(|c| format!("<td>{c}</td>"))
            .collect::<String>()
    );
    let got = parse_boc(&html);
    // data[-15] = cell45, data[-13] = cell47
    assert_eq!(got.get("buy"), Some(&"cell45".to_string()));
    assert_eq!(got.get("sell"), Some(&"cell47".to_string()));
}

#[test]
fn boc_parse_empty_when_few_cells() {
    let got = parse_boc("<td>1</td><td>2</td>");
    assert_eq!(got.len(), 0);
}

#[test]
fn unified_quote_from_sources() {
    let map: HashMap<String, easyquotation::Quote> =
        parse_tencent_response(&tencent_row(&[]), false)
            .into_values()
            .map(|q| (q.code.clone(), easyquotation::Quote::from(&q)))
            .collect();
    let uni = map.get("600000").unwrap();
    assert_eq!(uni.code, "600000");
    assert_eq!(uni.change_pct, Some(0.18));
    assert_eq!(uni.source, Some(easyquotation::Source::Tencent));
}

#[test]
fn unified_quote_from_sina_volume_scaled_to_shares() {
    // SinaQuote.turnover 单位为“手”，统一模型 Quote.volume 单位为“股”，必须 ×100
    let map = parse_sina_response(SINA_SAMPLE, false);
    let sina = map.get("600000").expect("应包含 600000");
    assert_eq!(sina.turnover, 2_584_885);
    let uni = easyquotation::Quote::from(sina);
    assert_eq!(uni.volume, Some(2_584_885.0 * 100.0));
    assert_eq!(uni.amount, Some(284_218_687.0));
    assert_eq!(uni.source, Some(easyquotation::Source::Sina));
}
