#![allow(dead_code)]
// 模块级 allow：3 个纯函数是 S2-07「GUI 位置恢复」的预留 API，
// 在 binary crate 的 bin target 里本轮暂不可达，避免 dead_code 挂 -D warnings。
//
// 窗口位置读写纯逻辑（阶段 2 / S2-06）：只交付「读 / 校验 / 序列化」，
// 不含任何平台条件编译、不读系统屏幕；屏幕矩形一律由调用方注入，便于离线单测。

/// 解析：长度必须恰为 2、两分量须能 `i32::try_from`；否则 None。
/// 负坐标合法（副屏可在左侧），不做任何屏幕相关收敛。
pub fn parse_window_pos(pos: &[i64]) -> Option<(i32, i32)> {
    match pos {
        [x, y] => Some((i32::try_from(*x).ok()?, i32::try_from(*y).ok()?)),
        _ => None,
    }
}

/// Slint/winit 隐藏窗口的离屏哨兵坐标（实测 -21333,-21333）。
/// 隐藏期间 position() 返回该值，绝不能当成用户位置落盘/恢复。
pub const HIDDEN_POS_SENTINEL: i32 = -21333;

/// 位置是否可信：排除隐藏哨兵与明显超出任何合理桌面范围的坐标。
/// 纯函数：±32768 覆盖多屏虚拟桌面的现实上限（远超 8K 多屏），
/// 又不误伤合法负坐标副屏。屏幕级精确收敛由调用方用 clamp_window_pos 做。
pub fn is_plausible_window_pos(pos: (i32, i32)) -> bool {
    const LIMIT: i32 = 32768;
    pos.0 != HIDDEN_POS_SENTINEL
        && pos.1 != HIDDEN_POS_SENTINEL
        && pos.0.abs() <= LIMIT
        && pos.1.abs() <= LIMIT
}

/// 序列化：恒返回长度 2 的 `Vec<i64>`。
pub fn encode_window_pos(pos: (i32, i32)) -> Vec<i64> {
    vec![i64::from(pos.0), i64::from(pos.1)]
}

/// 收敛到**注入的**虚拟桌面矩形（纯函数，不读系统、不查屏幕）：
/// `desktop = (min_x, min_y, max_x, max_y)`，`win = (宽, 高)`；
/// 保证 `x ∈ [min_x, max_x - win.0]`、`y ∈ [min_y, max_y - win.1]`；
/// 当桌面比窗口还小时退化为 `min`（clamp 上下界交叉时取下界）。
pub fn clamp_window_pos(
    pos: (i32, i32),
    win: (i32, i32),
    desktop: (i32, i32, i32, i32),
) -> (i32, i32) {
    let (min_x, min_y, max_x, max_y) = desktop;
    let hi_x = max_x.saturating_sub(win.0);
    let hi_y = max_y.saturating_sub(win.1);
    let x = if hi_x < min_x {
        min_x
    } else {
        pos.0.clamp(min_x, hi_x)
    };
    let y = if hi_y < min_y {
        min_y
    } else {
        pos.1.clamp(min_y, hi_y)
    };
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_window_pos_requires_exactly_two() {
        assert_eq!(parse_window_pos(&[]), None);
        assert_eq!(parse_window_pos(&[10]), None);
        assert_eq!(parse_window_pos(&[10, 20, 30]), None);
        assert_eq!(parse_window_pos(&[10, 20]), Some((10, 20)));
    }

    #[test]
    fn parse_window_pos_rejects_overflow() {
        let too_big = i64::from(i32::MAX) + 1;
        let too_small = i64::from(i32::MIN) - 1;
        assert_eq!(parse_window_pos(&[too_big, 0]), None);
        assert_eq!(parse_window_pos(&[0, too_small]), None);
        assert_eq!(
            parse_window_pos(&[i64::from(i32::MAX), 0]),
            Some((i32::MAX, 0))
        );
    }

    #[test]
    fn parse_window_pos_allows_negative_for_secondary_monitor() {
        assert_eq!(parse_window_pos(&[-1920, 100]), Some((-1920, 100)));
        assert_eq!(parse_window_pos(&[-100, -200]), Some((-100, -200)));
    }

    #[test]
    fn encode_window_pos_roundtrip() {
        for pos in [(0, 0), (100, 200), (-1920, 100), (i32::MAX, i32::MIN)] {
            let encoded = encode_window_pos(pos);
            assert_eq!(encoded.len(), 2);
            assert_eq!(parse_window_pos(&encoded), Some(pos));
        }
    }

    #[test]
    fn clamp_window_pos_clamps_to_desktop() {
        let desktop = (0, 0, 1920, 1080);
        let win = (300, 200);
        assert_eq!(clamp_window_pos((3000, 2000), win, desktop), (1620, 880));
        assert_eq!(clamp_window_pos((-50, -50), win, desktop), (0, 0));
        assert_eq!(clamp_window_pos((640, 480), win, desktop), (640, 480));
        // 负 min 的副屏桌面
        let secondary = (-1920, 0, 0, 1080);
        assert_eq!(clamp_window_pos((-3000, 500), win, secondary), (-1920, 500));
    }

    #[test]
    fn clamp_window_pos_handles_small_desktop() {
        // 桌面比窗口还小 → 上界 < 下界，退化为取下界
        let desktop = (0, 0, 100, 100);
        let win = (300, 200);
        assert_eq!(clamp_window_pos((50, 50), win, desktop), (0, 0));
        assert_eq!(clamp_window_pos((-999, -999), win, desktop), (0, 0));
        assert_eq!(clamp_window_pos((999, 999), win, desktop), (0, 0));
    }

    #[test]
    fn plausible_pos_rejects_hidden_sentinel_and_absurd_coords() {
        // Slint 隐藏窗口哨兵：两个分量任一命中都拒绝
        assert!(!is_plausible_window_pos((-21333, -21333)));
        assert!(!is_plausible_window_pos((-21333, 100)));
        assert!(!is_plausible_window_pos((100, -21333)));
        // 明显离屏的极端值
        assert!(!is_plausible_window_pos((100_000, 0)));
        assert!(!is_plausible_window_pos((0, -100_000)));
        // 合法位置（含副屏负坐标）保留
        assert!(is_plausible_window_pos((0, 0)));
        assert!(is_plausible_window_pos((-1920, 100)));
        assert!(is_plausible_window_pos((3840, 2160)));
    }
}
