//! 창 위치와 크기 계산. Tauri에 의존하지 않는 순수 함수만 두어 테스트한다.
//! 위치는 물리 픽셀, 크기는 논리 픽셀을 기준으로 한다.

/// 머리줄 높이(논리 픽셀). 화면의 CSS와 같아야 한다.
pub const HEADER_HEIGHT: f64 = 32.0;
pub const DEFAULT_WIDTH: f64 = 260.0;
pub const DEFAULT_HEIGHT: f64 = 240.0;
pub const MIN_WIDTH: f64 = 160.0;
pub const MIN_HEIGHT: f64 = 120.0;
/// `+`로 새 메모를 띄울 때 비켜나는 거리(논리 픽셀).
pub const NEW_NOTE_OFFSET: f64 = 30.0;
/// 머리줄이 이만큼(논리 픽셀) 보여야 끌어서 옮길 수 있다고 본다.
const MIN_VISIBLE_HEADER_WIDTH: f64 = 60.0;

/// Windows가 최소화한 창에 주는 위치. 이 값은 저장하지 않는다.
const MINIMIZED_COORD: i32 = -32000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.width
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }
    fn intersection(&self, other: &Rect) -> Option<Rect> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        (right > x && bottom > y).then(|| Rect { x, y, width: right - x, height: bottom - y })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorArea {
    /// 작업 표시줄을 뺀 영역(물리 픽셀).
    pub work: Rect,
    pub scale: f64,
}

fn to_physical(logical: f64, scale: f64) -> i32 {
    (logical * scale).round() as i32
}

/// 머리줄이 어느 모니터에서든 충분히 보이는가.
pub fn header_visible(x: i32, y: i32, width: f64, monitors: &[MonitorArea]) -> bool {
    monitors.iter().any(|m| {
        let header = Rect {
            x,
            y,
            width: to_physical(width, m.scale),
            height: to_physical(HEADER_HEIGHT, m.scale),
        };
        match header.intersection(&m.work) {
            Some(visible) => {
                let need_width = to_physical(MIN_VISIBLE_HEADER_WIDTH, m.scale).min(header.width);
                visible.width >= need_width && visible.height * 2 >= header.height
            }
            None => false,
        }
    })
}

/// 창을 영역 안으로 옮긴 위치. 창이 영역보다 크면 왼쪽 위에 맞춘다.
pub fn fit_into(width: i32, height: i32, x: i32, y: i32, area: &Rect) -> (i32, i32) {
    let fx = x.min(area.right() - width).max(area.x);
    let fy = y.min(area.bottom() - height).max(area.y);
    (fx, fy)
}

/// 저장된 위치가 화면 밖이면 주 모니터 안으로 옮긴다.
/// `height`는 실제로 보일 높이(접힌 창이면 머리줄 높이)다.
pub fn ensure_visible(
    x: i32,
    y: i32,
    width: f64,
    height: f64,
    monitors: &[MonitorArea],
    primary: &MonitorArea,
) -> (i32, i32) {
    if header_visible(x, y, width, monitors) {
        return (x, y);
    }
    fit_into(
        to_physical(width, primary.scale),
        to_physical(height, primary.scale),
        x,
        y,
        &primary.work,
    )
}

/// 영역 가운데에 놓을 위치.
pub fn centered(width: f64, height: f64, monitor: &MonitorArea) -> (i32, i32) {
    let w = to_physical(width, monitor.scale);
    let h = to_physical(height, monitor.scale);
    let x = monitor.work.x + (monitor.work.width - w) / 2;
    let y = monitor.work.y + (monitor.work.height - h) / 2;
    fit_into(w, h, x, y, &monitor.work)
}

/// 기준 창에서 조금 비켜난 위치.
pub fn offset_from(x: i32, y: i32, scale: f64, steps: i32) -> (i32, i32) {
    let d = to_physical(NEW_NOTE_OFFSET, scale) * steps;
    (x + d, y + d)
}

/// 자석 정렬이 붙기 시작하는 거리(논리 픽셀).
pub const SNAP_DISTANCE: f64 = 12.0;

pub fn snap_threshold(scale: f64) -> i32 {
    to_physical(SNAP_DISTANCE, scale)
}

/// 자석 정렬. 끌고 있는 창을 가까운 다른 메모의 가장자리에 맞추는 이동량을 돌려준다.
/// 좌우는 세로로 겹치거나 가까운 메모에만, 위아래는 가로로 겹치거나 가까운 메모에만 붙는다.
/// 옆에 붙이는 것(내 오른쪽 = 남의 왼쪽)과 줄 맞추기(내 왼쪽 = 남의 왼쪽)를 모두 본다.
/// 모든 사각형은 화면에 보이는 테두리 기준 물리 픽셀이다.
pub fn snap_offset(moving: &Rect, others: &[Rect], threshold: i32) -> (i32, i32) {
    fn consider(best: &mut Option<i32>, d: i32, threshold: i32) {
        if d.abs() <= threshold && best.is_none_or(|b| d.abs() < b.abs()) {
            *best = Some(d);
        }
    }
    let mut dx = None;
    let mut dy = None;
    for o in others {
        let near_vertically = moving.y < o.bottom() + threshold && o.y < moving.bottom() + threshold;
        let near_horizontally = moving.x < o.right() + threshold && o.x < moving.right() + threshold;
        if near_vertically {
            for d in [
                o.right() - moving.x,
                o.x - moving.right(),
                o.x - moving.x,
                o.right() - moving.right(),
            ] {
                consider(&mut dx, d, threshold);
            }
        }
        if near_horizontally {
            for d in [
                o.bottom() - moving.y,
                o.y - moving.bottom(),
                o.y - moving.y,
                o.bottom() - moving.bottom(),
            ] {
                consider(&mut dy, d, threshold);
            }
        }
    }
    (dx.unwrap_or(0), dy.unwrap_or(0))
}

pub const TABS_DEFAULT_WIDTH: f64 = 640.0;
pub const TABS_DEFAULT_HEIGHT: f64 = 480.0;
pub const TABS_MIN_WIDTH: f64 = 400.0;
pub const TABS_MIN_HEIGHT: f64 = 300.0;

/// 설정에 저장하는 창 위치와 크기. 위치는 물리 픽셀, 크기는 논리 픽셀이다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SavedWindow {
    pub x: i32,
    pub y: i32,
    pub width: f64,
    pub height: f64,
}

pub fn format_saved_window(w: &SavedWindow) -> String {
    format!("{},{},{},{}", w.x, w.y, w.width, w.height)
}

/// 저장된 값을 읽는다. 형식이 틀리면 `None`, 최소 크기보다 작으면 최소 크기로 올린다.
pub fn parse_saved_window(s: &str, min_width: f64, min_height: f64) -> Option<SavedWindow> {
    let mut parts = s.split(',').map(str::trim);
    let x = parts.next()?.parse().ok()?;
    let y = parts.next()?.parse().ok()?;
    let width: f64 = parts.next()?.parse().ok()?;
    let height: f64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !width.is_finite() || !height.is_finite() {
        return None;
    }
    Some(SavedWindow { x, y, width: width.max(min_width), height: height.max(min_height) })
}

/// 창 이벤트로 받은 위치와 크기 중 저장할 값.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StoredBounds {
    pub x: i32,
    pub y: i32,
    pub width: f64,
    /// `None`이면 높이를 바꾸지 않는다.
    pub height: Option<f64>,
}

/// 물리 크기를 논리 크기로 바꿔 저장할 값을 만든다.
/// 최소화 상태, 0 크기는 저장하지 않는다.
/// 접힌 창의 높이는 펼친 높이로 저장하지 않는다. 펼친 창은 최소 높이보다 작을 수 없으므로
/// 그보다 작은 값도 접는 중에 온 값으로 보고 무시한다.
pub fn bounds_to_store(
    x: i32,
    y: i32,
    physical_width: u32,
    physical_height: u32,
    scale: f64,
    collapsed: bool,
) -> Option<StoredBounds> {
    if x <= MINIMIZED_COORD || y <= MINIMIZED_COORD || physical_width == 0 || physical_height == 0 {
        return None;
    }
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    // 논리 크기를 정수로 반올림한다. 소수를 그대로 두면 배율이 다른 모니터를 오갈 때
    // 반올림 오차가 쌓여 창이 조금씩 커지거나 작아진다. 정수면 배율 1 이상에서 왕복해도 같다.
    let width = (physical_width as f64 / scale).round();
    let height = (physical_height as f64 / scale).round();
    let height = (!collapsed && height >= MIN_HEIGHT).then_some(height);
    Some(StoredBounds { x, y, width, height })
}

/// `+`로 만드는 새 메모의 너비(논리 픽셀). 누른 메모와 같은 너비로 하고, 읽을 수 없으면 기본 너비다.
/// 저장하는 크기와 같이 정수로 반올림한다.
pub fn new_note_width(physical_width: u32, scale: f64) -> f64 {
    if physical_width == 0 || !(scale.is_finite() && scale > 0.0) {
        return DEFAULT_WIDTH;
    }
    (physical_width as f64 / scale).round().max(MIN_WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_window_round_trips_and_rejects_garbage() {
        let w = SavedWindow { x: -1200, y: 40, width: 700.0, height: 520.0 };
        let text = format_saved_window(&w);
        assert_eq!(parse_saved_window(&text, 400.0, 300.0), Some(w));
        assert_eq!(
            parse_saved_window("10,20,100,50", 400.0, 300.0),
            Some(SavedWindow { x: 10, y: 20, width: 400.0, height: 300.0 })
        );
        for bad in ["", "1,2,3", "1,2,3,4,5", "a,2,3,4", "1,2,NaN,4", "1,2,inf,4"] {
            assert_eq!(parse_saved_window(bad, 400.0, 300.0), None, "{bad}");
        }
    }

    fn monitor(x: i32, y: i32, w: i32, h: i32, scale: f64) -> MonitorArea {
        MonitorArea { work: Rect { x, y, width: w, height: h }, scale }
    }

    #[test]
    fn window_on_screen_stays() {
        let m = [monitor(0, 0, 1920, 1040, 1.0)];
        assert_eq!(ensure_visible(100, 100, 260.0, 240.0, &m, &m[0]), (100, 100));
    }

    #[test]
    fn window_on_removed_monitor_moves_into_primary() {
        // 오른쪽 보조 모니터(1920~3840)에 있던 창. 보조 모니터를 뺐다.
        let m = [monitor(0, 0, 1920, 1040, 1.0)];
        let (x, y) = ensure_visible(2500, 300, 260.0, 240.0, &m, &m[0]);
        assert_eq!((x, y), (1920 - 260, 300));
        assert!(header_visible(x, y, 260.0, &m));
    }

    #[test]
    fn window_on_left_monitor_with_negative_coords_moves_into_primary() {
        let m = [monitor(0, 0, 1920, 1040, 1.5)];
        let (x, y) = ensure_visible(-1500, -200, 260.0, 240.0, &m, &m[0]);
        assert_eq!((x, y), (0, 0));
    }

    #[test]
    fn window_on_existing_secondary_monitor_stays() {
        let m = [monitor(0, 0, 1920, 1040, 1.0), monitor(1920, 0, 2560, 1400, 1.5)];
        assert_eq!(ensure_visible(2500, 300, 260.0, 240.0, &m, &m[0]), (2500, 300));
    }

    #[test]
    fn header_above_screen_top_is_not_visible() {
        let m = [monitor(0, 0, 1920, 1040, 1.0)];
        // 머리줄 32px 중 위쪽 20px가 화면 밖
        assert!(!header_visible(100, -20, 260.0, &m));
        assert!(header_visible(100, -10, 260.0, &m));
        assert_eq!(ensure_visible(100, -20, 260.0, 240.0, &m, &m[0]), (100, 0));
    }

    #[test]
    fn header_mostly_off_right_edge_is_not_visible() {
        let m = [monitor(0, 0, 1920, 1040, 1.0)];
        assert!(!header_visible(1900, 100, 260.0, &m), "20px만 보임");
        assert!(header_visible(1850, 100, 260.0, &m), "70px 보임");
    }

    #[test]
    fn window_below_taskbar_moves_up() {
        // 작업 영역은 1040까지(아래 40px가 작업 표시줄)
        let m = [monitor(0, 0, 1920, 1040, 1.0)];
        assert_eq!(ensure_visible(100, 1030, 260.0, 240.0, &m, &m[0]), (100, 1040 - 240));
    }

    #[test]
    fn window_larger_than_screen_aligns_top_left() {
        let area = Rect { x: 0, y: 0, width: 800, height: 600 };
        assert_eq!(fit_into(1000, 900, 50, 50, &area), (0, 0));
    }

    #[test]
    fn collapsed_window_uses_header_height_when_fitting() {
        let m = [monitor(0, 0, 1920, 1040, 1.0)];
        assert_eq!(ensure_visible(100, 5000, 260.0, HEADER_HEIGHT, &m, &m[0]), (100, 1040 - 32));
    }

    #[test]
    fn centered_on_scaled_monitor() {
        let m = monitor(0, 0, 1920, 1040, 1.5);
        // 260x240 논리 = 390x360 물리
        assert_eq!(centered(260.0, 240.0, &m), ((1920 - 390) / 2, (1040 - 360) / 2));
    }

    #[test]
    fn offset_scales_with_monitor() {
        assert_eq!(offset_from(100, 100, 1.0, 1), (130, 130));
        assert_eq!(offset_from(100, 100, 1.5, 2), (190, 190));
    }

    #[test]
    fn bounds_convert_physical_size_to_logical() {
        let b = bounds_to_store(10, 20, 390, 360, 1.5, false).unwrap();
        assert_eq!(b, StoredBounds { x: 10, y: 20, width: 260.0, height: Some(240.0) });
    }

    #[test]
    fn moving_between_scales_does_not_grow_or_shrink() {
        // 100%와 150%, 125%, 175% 모니터를 여러 번 오가도 논리 크기가 그대로다.
        let mut width = 261.0_f64;
        let mut height = 243.0_f64;
        for _ in 0..50 {
            for scale in [1.0, 1.5, 1.25, 1.75] {
                let pw = (width * scale).round() as u32;
                let ph = (height * scale).round() as u32;
                let b = bounds_to_store(0, 0, pw, ph, scale, false).unwrap();
                width = b.width;
                height = b.height.unwrap();
            }
        }
        assert_eq!(width, 261.0);
        assert_eq!(height, 243.0);
    }

    #[test]
    fn odd_physical_sizes_round_to_whole_logical_pixels() {
        let b = bounds_to_store(0, 0, 391, 361, 1.5, false).unwrap();
        assert_eq!((b.width, b.height), (261.0, Some(241.0)));
        let b = bounds_to_store(0, 0, 326, 301, 1.25, false).unwrap();
        assert_eq!((b.width, b.height), (261.0, Some(241.0)));
    }

    #[test]
    fn collapsed_height_is_never_stored() {
        let b = bounds_to_store(0, 0, 260, 32, 1.0, true).unwrap();
        assert_eq!(b.height, None);
        assert_eq!(b.width, 260.0);
        // 펼친 직후에 늦게 도착한 접힌 크기도 무시한다.
        assert_eq!(bounds_to_store(0, 0, 260, 32, 1.0, false).unwrap().height, None);
        // 펼친 크기는 저장한다.
        assert_eq!(bounds_to_store(0, 0, 260, 120, 1.0, false).unwrap().height, Some(120.0));
    }

    fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect { x, y, width, height }
    }

    #[test]
    fn snaps_beside_another_note_and_aligns_tops() {
        let other = rect(0, 0, 260, 240);
        // 오른쪽에 8px 떨어져 있고 위쪽이 10px 어긋남
        let moving = rect(268, 10, 260, 240);
        assert_eq!(snap_offset(&moving, &[other], 12), (-8, -10));
    }

    #[test]
    fn snaps_to_left_side_of_another_note() {
        let other = rect(500, 100, 260, 240);
        let moving = rect(500 - 260 - 5, 300, 260, 240);
        assert_eq!(snap_offset(&moving, &[other], 12).0, 5);
    }

    #[test]
    fn snaps_below_another_note_and_aligns_left_edges() {
        let other = rect(100, 100, 260, 240);
        let moving = rect(106, 100 + 240 + 7, 260, 120);
        assert_eq!(snap_offset(&moving, &[other], 12), (-6, -7));
    }

    #[test]
    fn far_notes_do_not_snap() {
        let other = rect(0, 0, 260, 240);
        assert_eq!(snap_offset(&rect(300, 0, 260, 240), &[other], 12), (0, 0));
        // 좌우 가장자리는 가깝지만 세로로 멀리 떨어진 메모에는 붙지 않는다.
        assert_eq!(snap_offset(&rect(262, 600, 260, 240), &[other], 12), (0, 0));
    }

    #[test]
    fn new_note_takes_the_width_of_the_note_it_came_from() {
        assert_eq!(new_note_width(400, 1.0), 400.0);
        assert_eq!(new_note_width(601, 1.5), 401.0);
        assert_eq!(new_note_width(100, 1.0), MIN_WIDTH);
        assert_eq!(new_note_width(0, 1.0), DEFAULT_WIDTH);
        assert_eq!(new_note_width(400, 0.0), DEFAULT_WIDTH);
        assert_eq!(new_note_width(400, f64::NAN), DEFAULT_WIDTH);
    }

    #[test]
    fn threshold_is_inclusive_and_nearest_edge_wins() {
        let a = rect(0, 0, 100, 100);
        let b = rect(0, 200, 100, 100);
        assert_eq!(snap_offset(&rect(112, 0, 50, 50), &[a], 12).0, -12);
        assert_eq!(snap_offset(&rect(113, 0, 50, 50), &[a], 12).0, 0);
        // a의 아래(100)에서 3px, b의 위(200)에서 2px 떨어져 있으면 더 가까운 b에 붙는다.
        let between = rect(0, 103, 100, 95);
        assert_eq!(snap_offset(&between, &[a, b], 12).1, 2);
    }

    #[test]
    fn no_other_notes_means_no_snap() {
        assert_eq!(snap_offset(&rect(5, 5, 100, 100), &[], 12), (0, 0));
    }

    #[test]
    fn snap_threshold_scales_with_monitor() {
        assert_eq!(snap_threshold(1.0), 12);
        assert_eq!(snap_threshold(1.5), 18);
    }

    #[test]
    fn minimized_or_zero_size_is_ignored() {
        assert_eq!(bounds_to_store(-32000, -32000, 160, 28, 1.0, false), None);
        assert_eq!(bounds_to_store(10, 10, 0, 0, 1.0, false), None);
        assert_eq!(bounds_to_store(10, 10, 100, 100, 0.0, false), None);
    }
}
