//! 메모 창, 목록 창, 탭 창 만들기, 위치 보정, 창 이벤트, 보기 방식 바꾸기.
//! 창을 만드는 함수는 async로 두고 비동기 작업 안에서만 부른다.
//! Windows에서 동기 명령이나 이벤트 핸들러 안에서 창을 만들면 멈출 수 있다.

use crate::db::{self, ViewMode, WindowState};
use crate::error::{Error, Result};
use crate::geometry::{self, MonitorArea, Rect, SavedWindow};
use crate::state::{lock, AppState};
use serde::Serialize;
use std::time::{Duration, Instant};
use tauri::menu::{IsMenuItem, Menu, MenuItem, Submenu};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, Window, WindowEvent,
};

pub const NOTE_LABEL_PREFIX: &str = "note-";
pub const LIST_LABEL: &str = "list";
pub const TABS_LABEL: &str = "tabs";
/// 탭 우클릭 메뉴 항목 id의 앞부분. 뒤에 "color:{색}:{id}" 또는 "delete::{id}"를 붙인다.
pub const TABS_MENU_PREFIX: &str = "tabs-menu:";
/// 메모 창 우클릭 메뉴의 "삭제" 항목 id. 뒤에 창 라벨을 붙인다.
pub const NOTE_DELETE_MENU_PREFIX: &str = "note-delete:";
const SETTING_INITIALIZED: &str = "initialized";

pub const EVENT_HIDE_REQUEST: &str = "note:hide-request";
pub const EVENT_DELETE_REQUEST: &str = "note:delete-request";
pub const EVENT_FLUSH_REQUEST: &str = "note:flush-request";
/// 저장 확인 뒤 잠근 입력을 다시 풀라는 알림. 창을 닫지 않기로 했을 때 보낸다.
pub const EVENT_FLUSH_RELEASE: &str = "note:flush-release";
pub const EVENT_NOTES_CHANGED: &str = "notes-changed";
pub const EVENT_TABS_SELECT: &str = "tabs:select";
pub const EVENT_TABS_MENU: &str = "tabs:menu";
/// 목록 창에서 열 탭. 이미 열린 목록 창에 보낸다.
pub const EVENT_LIST_TAB: &str = "list:tab";
/// 목록 창의 설정 탭.
pub const LIST_TAB_SETTINGS: &str = "settings";

/// 메모 창에 보내는 요청. `label`이 없으면 모든 메모 창이 대상이다.
#[derive(Debug, Clone, Serialize)]
pub struct NoteRequest {
    pub label: Option<String>,
}

/// 탭 우클릭 메뉴에서 고른 것. 탭 창이 처리한다.
#[derive(Debug, Clone, Serialize)]
pub struct TabsMenuAction {
    pub action: &'static str,
    pub id: String,
    pub color: Option<String>,
}

/// 메모가 바뀌었다고 목록 창과 탭 창에 알린다. 창이 없으면 아무것도 하지 않는다.
pub fn notify_notes_changed(app: &AppHandle) {
    notify_list(app);
    let _ = app.emit_to(TABS_LABEL, EVENT_NOTES_CHANGED, ());
}

/// 목록 창에만 알린다. 탭 창 스스로 바꾼 것은 탭 창이 이미 알고 있다.
pub fn notify_list(app: &AppHandle) {
    let _ = app.emit_to(LIST_LABEL, EVENT_NOTES_CHANGED, ());
}

fn view_mode(app: &AppHandle) -> ViewMode {
    app.state::<AppState>().view_mode()
}

/// 이미 열린 창을 되돌려 보이고, `focus`면 앞으로 가져온다.
fn bring_back(window: &WebviewWindow, focus: bool) -> Result<()> {
    window.unminimize()?;
    window.show()?;
    if focus {
        window.set_focus()?;
    }
    Ok(())
}

pub fn note_label(id: &str) -> String {
    format!("{NOTE_LABEL_PREFIX}{id}")
}

pub fn note_id_from_label(label: &str) -> Option<&str> {
    label.strip_prefix(NOTE_LABEL_PREFIX).filter(|id| !id.is_empty())
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn to_area(m: &tauri::Monitor) -> MonitorArea {
    let work = m.work_area();
    MonitorArea {
        work: Rect {
            x: work.position.x,
            y: work.position.y,
            width: work.size.width as i32,
            height: work.size.height as i32,
        },
        scale: m.scale_factor(),
    }
}

/// 연결된 모니터들과 주 모니터. 모니터 정보를 못 얻으면 흔한 화면 크기로 가정한다.
fn monitor_areas(app: &AppHandle) -> (Vec<MonitorArea>, MonitorArea) {
    let monitors: Vec<MonitorArea> = app
        .available_monitors()
        .map(|list| list.iter().map(to_area).collect())
        .unwrap_or_default();
    let primary = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| to_area(&m))
        .or_else(|| monitors.first().copied())
        .unwrap_or(MonitorArea {
            work: Rect { x: 0, y: 0, width: 1280, height: 720 },
            scale: 1.0,
        });
    let monitors = if monitors.is_empty() { vec![primary] } else { monitors };
    (monitors, primary)
}

/// 메모 창을 띄운다. 이미 열려 있으면 보이게 하고 앞으로 가져온다.
/// 창은 숨긴 채 만들고, 화면이 그려진 뒤 `window_ready`에서 보인다.
pub async fn open_note_window(app: &AppHandle, id: &str, win: &WindowState, focus: bool) -> Result<()> {
    let state = app.state::<AppState>();
    // 탭 창으로 보는 동안에는 포스트잇 창을 띄우지 않는다. 같은 메모를 두 창에서 고치지 않게 한다.
    // 복원하는 동안에도 띄우지 않는다. 복원이 끝나면 다시 연다.
    if state.view_mode() == ViewMode::Tabs || state.is_restoring() {
        return Ok(());
    }
    let label = note_label(id);
    if let Some(existing) = app.get_webview_window(&label) {
        return bring_back(&existing, focus);
    }

    let collapsed = win.is_collapsed;
    let shown_height = if collapsed { geometry::HEADER_HEIGHT } else { win.height };
    let (monitors, primary) = monitor_areas(app);
    let (x, y) = geometry::ensure_visible(win.x, win.y, win.width, shown_height, &monitors, &primary);

    state.set_collapsed_flag(&label, collapsed);
    if focus {
        state.request_focus_on_ready(&label);
    }

    let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
        .title("토마토메모")
        .decorations(false)
        .shadow(true)
        .skip_taskbar(true)
        .maximizable(false)
        .minimizable(false)
        .resizable(!collapsed)
        .min_inner_size(
            geometry::MIN_WIDTH,
            if collapsed { geometry::HEADER_HEIGHT } else { geometry::MIN_HEIGHT },
        )
        .inner_size(win.width, shown_height)
        .always_on_top(win.always_on_top)
        .visible(false)
        .focused(focus)
        .build()?;
    // 만드는 사이에 탭 창으로 바뀌었거나 복원이 시작됐으면 닫는다.
    // 바꾸는 쪽이 창을 닫을 때 이 창은 아직 없었을 수 있다.
    if state.view_mode() == ViewMode::Tabs || state.is_restoring() {
        let _ = window.destroy();
        return Ok(());
    }

    // 위치는 물리 픽셀로 정한다. 그다음 크기를 논리 픽셀로 다시 정해서
    // 배율이 다른 모니터로 옮겨진 경우에도 크기가 그대로 되게 한다.
    window.set_position(PhysicalPosition::new(x, y))?;
    window.set_size(LogicalSize::new(win.width, shown_height))?;
    crate::platform::attach_magnet(&window);

    show_later_if_not_ready(&window);
    Ok(())
}

const READY_FALLBACK: Duration = Duration::from_secs(3);

/// 화면이 준비 알림을 보내지 못해도 창이 숨은 채로 남지 않게 한다.
fn show_later_if_not_ready(window: &WebviewWindow) {
    let fallback = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(READY_FALLBACK);
        if fallback.is_visible().ok() == Some(false) {
            eprintln!("준비 알림이 없어 창을 보입니다 ({})", fallback.label());
            let state = fallback.state::<AppState>();
            let _ = show_when_ready(&fallback, &state);
        }
    });
}

/// 목록 창을 띄운다. 이미 열려 있으면 앞으로 가져온다. `tab`이 있으면 그 탭을 연다.
pub async fn open_list_window(app: &AppHandle, tab: Option<&'static str>) -> Result<()> {
    if let Some(existing) = app.get_webview_window(LIST_LABEL) {
        if let Some(tab) = tab {
            let _ = app.emit_to(LIST_LABEL, EVENT_LIST_TAB, tab);
        }
        return bring_back(&existing, true);
    }
    let state = app.state::<AppState>();
    state.request_focus_on_ready(LIST_LABEL);
    let window = WebviewWindowBuilder::new(app, LIST_LABEL, WebviewUrl::App("index.html".into()))
        .title("토마토메모")
        .inner_size(LIST_WIDTH, LIST_HEIGHT)
        .min_inner_size(LIST_MIN_WIDTH, LIST_MIN_HEIGHT)
        .center()
        .maximizable(false)
        .visible(false)
        // 처음 열 탭을 화면이 시작할 때 읽게 한다. `tab`은 이 파일의 상수뿐이다.
        .initialization_script(format!("window.__tomatoListTab = {:?};", tab.unwrap_or("notes")))
        .build()?;
    show_later_if_not_ready(&window);
    Ok(())
}

/// 탭 창을 띄운다. 이미 열려 있으면 앞으로 가져온다. 위치와 크기는 지난번 그대로다.
/// 포스트잇으로 보는 동안에는 띄우지 않는다.
pub async fn open_tabs_window(app: &AppHandle, focus: bool) -> Result<()> {
    let state = app.state::<AppState>();
    if state.view_mode() != ViewMode::Tabs || state.is_restoring() {
        return Ok(());
    }
    if let Some(existing) = app.get_webview_window(TABS_LABEL) {
        return bring_back(&existing, focus);
    }
    let saved = db::get_setting(&state.db(), db::SETTING_TABS_BOUNDS)?.and_then(|s| {
        geometry::parse_saved_window(&s, geometry::TABS_MIN_WIDTH, geometry::TABS_MIN_HEIGHT)
    });
    if focus {
        state.request_focus_on_ready(TABS_LABEL);
    }
    let (width, height) = saved.map_or(
        (geometry::TABS_DEFAULT_WIDTH, geometry::TABS_DEFAULT_HEIGHT),
        |w| (w.width, w.height),
    );
    let mut builder = WebviewWindowBuilder::new(app, TABS_LABEL, WebviewUrl::App("index.html".into()))
        .title("토마토메모")
        .inner_size(width, height)
        .min_inner_size(geometry::TABS_MIN_WIDTH, geometry::TABS_MIN_HEIGHT)
        .visible(false)
        .focused(focus);
    if saved.is_none() {
        builder = builder.center();
    }
    let window = builder.build()?;
    // 만드는 사이에 포스트잇으로 바뀌었거나 복원이 시작됐으면 닫는다.
    if state.view_mode() != ViewMode::Tabs || state.is_restoring() {
        let _ = window.destroy();
        return Ok(());
    }
    if let Some(w) = saved {
        let (monitors, primary) = monitor_areas(app);
        let (x, y) = geometry::ensure_visible(w.x, w.y, w.width, w.height, &monitors, &primary);
        window.set_position(PhysicalPosition::new(x, y))?;
        window.set_size(LogicalSize::new(w.width, w.height))?;
    }
    show_later_if_not_ready(&window);
    Ok(())
}

/// 탭 창의 위치와 크기를 저장한다. 창을 닫거나 종료할 때 부른다.
fn save_tabs_bounds(app: &AppHandle) {
    let Some(window) = app.get_webview_window(TABS_LABEL) else { return };
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let (Ok(pos), Ok(size), Ok(scale)) =
        (window.outer_position(), window.inner_size(), window.scale_factor())
    else {
        return;
    };
    let Some(bounds) = geometry::bounds_to_store(pos.x, pos.y, size.width, size.height, scale, false)
    else {
        return;
    };
    let Some(height) = bounds.height else { return };
    let saved = SavedWindow { x: bounds.x, y: bounds.y, width: bounds.width, height };
    let state = app.state::<AppState>();
    if let Err(e) =
        db::set_setting(&state.db(), db::SETTING_TABS_BOUNDS, &geometry::format_saved_window(&saved))
    {
        eprintln!("탭 창 위치를 저장하지 못했습니다: {e}");
    }
}

/// 탭 창에서 이 메모의 탭을 연다. 탭 창이 없으면 띄운다.
async fn show_tab(app: &AppHandle, id: &str) -> Result<()> {
    {
        let state = app.state::<AppState>();
        db::set_setting(&state.db(), db::SETTING_TABS_SELECTED, id)?;
    }
    if app.get_webview_window(TABS_LABEL).is_some() {
        let _ = app.emit_to(TABS_LABEL, EVENT_TABS_SELECT, id.to_string());
    }
    open_tabs_window(app, true).await
}

/// 탭 창의 `×`. 화면이 저장을 마친 뒤 부른다. 내용이 공백뿐인 메모는 지운다.
pub fn close_tabs_window(app: &AppHandle) -> Result<()> {
    save_tabs_bounds(app);
    discard_blank_notes(app)?;
    notify_list(app);
    if let Some(window) = app.get_webview_window(TABS_LABEL) {
        window.destroy()?;
    }
    Ok(())
}

fn discard_blank_notes(app: &AppHandle) -> Result<()> {
    let state = app.state::<AppState>();
    let discarded = {
        let mut conn = state.db();
        db::discard_blank_notes(&mut conn)?
    };
    for id in &discarded {
        state.forget_bounds(id);
    }
    Ok(())
}

fn color_name(color: &str) -> &'static str {
    match color {
        "yellow" => "노랑",
        "green" => "초록",
        "pink" => "분홍",
        "purple" => "보라",
        "blue" => "파랑",
        _ => "회색",
    }
}

/// 탭 우클릭 메뉴: 색 바꾸기, 삭제.
pub fn show_tabs_menu(window: &WebviewWindow, id: &str) -> Result<()> {
    let app = window.app_handle();
    let colors = db::COLORS
        .iter()
        .map(|c| {
            MenuItem::with_id(app, format!("{TABS_MENU_PREFIX}color:{c}:{id}"), color_name(c), true, None::<&str>)
        })
        .collect::<tauri::Result<Vec<_>>>()?;
    let color_refs: Vec<&dyn IsMenuItem<tauri::Wry>> =
        colors.iter().map(|m| m as &dyn IsMenuItem<tauri::Wry>).collect();
    let color_menu = Submenu::with_items(app, "색 바꾸기", true, &color_refs)?;
    let delete =
        MenuItem::with_id(app, format!("{TABS_MENU_PREFIX}delete::{id}"), "삭제", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&color_menu, &delete])?;
    window.popup_menu(&menu)?;
    Ok(())
}

/// 탭 우클릭 메뉴에서 고른 것을 탭 창에 넘긴다. `rest`는 메뉴 id에서 앞부분을 뺀 것이다.
pub fn handle_tabs_menu(app: &AppHandle, rest: &str) {
    let mut parts = rest.splitn(3, ':');
    let (Some(action), Some(color), Some(id)) = (parts.next(), parts.next(), parts.next()) else {
        return;
    };
    let action = match action {
        "color" if db::COLORS.contains(&color) => "color",
        "delete" => "delete",
        _ => return,
    };
    let payload = TabsMenuAction {
        action,
        id: id.to_string(),
        color: (!color.is_empty()).then(|| color.to_string()),
    };
    let _ = app.emit_to(TABS_LABEL, EVENT_TABS_MENU, payload);
}

const LIST_WIDTH: f64 = 380.0;
const LIST_HEIGHT: f64 = 560.0;
const LIST_MIN_WIDTH: f64 = 300.0;
const LIST_MIN_HEIGHT: f64 = 360.0;

/// 목록에서 고른 메모를 바탕화면에 띄우고 앞으로 가져온다. 숨긴 메모도 다시 띄운다.
/// 탭 창으로 볼 때는 그 메모의 탭을 연다.
pub async fn open_note(app: &AppHandle, id: &str) -> Result<()> {
    if view_mode(app) == ViewMode::Tabs {
        {
            let state = app.state::<AppState>();
            db::get_note(&state.db(), id)?.ok_or(Error::NoteNotFound)?;
        }
        return show_tab(app, id).await;
    }
    let win = {
        let state = app.state::<AppState>();
        let conn = state.db();
        db::show_note(&conn, id)?
    };
    notify_notes_changed(app);
    open_note_window(app, id, &win, true).await
}

/// 메모 창 머리줄의 우클릭 메뉴.
pub fn show_note_menu(window: &WebviewWindow) -> Result<()> {
    let app = window.app_handle();
    let delete = MenuItem::with_id(
        app,
        format!("{NOTE_DELETE_MENU_PREFIX}{}", window.label()),
        "삭제",
        true,
        None::<&str>,
    )?;
    let menu = Menu::with_items(app, &[&delete])?;
    window.popup_menu(&menu)?;
    Ok(())
}

/// 우클릭 메뉴에서 "삭제"를 골랐다. 그 창이 저장을 마친 뒤 스스로 휴지통으로 보낸다.
pub fn request_delete(app: &AppHandle, label: &str) {
    let _ = app.emit(EVENT_DELETE_REQUEST, NoteRequest { label: Some(label.to_string()) });
}

/// 화면이 준비된 창을 보인다.
pub fn show_when_ready(window: &WebviewWindow, state: &AppState) -> Result<()> {
    window.show()?;
    if state.take_focus_on_ready(window.label()) {
        window.set_focus()?;
    }
    Ok(())
}

/// 새 메모를 만들고 띄운다. 탭 창으로 볼 때는 탭 창에서 연다.
pub async fn create_note(app: &AppHandle, near: Option<&WebviewWindow>) -> Result<()> {
    let (id, win) = create_note_record(app, near)?;
    notify_notes_changed(app);
    if view_mode(app) == ViewMode::Tabs {
        show_tab(app, &id).await
    } else {
        open_note_window(app, &id, &win, true).await
    }
}

/// 탭 창의 `+`. 새 메모를 만들어 고른 탭으로 저장하고 id를 돌려준다. 탭 창이 스스로 연다.
pub fn create_tab_note(app: &AppHandle) -> Result<String> {
    let (id, _) = create_note_record(app, None)?;
    let state = app.state::<AppState>();
    db::set_setting(&state.db(), db::SETTING_TABS_SELECTED, &id)?;
    notify_list(app);
    Ok(id)
}

/// 새 메모를 DB에 만든다. `near`가 있으면 그 창에서 조금 비켜난 곳에 그 창과 같은 너비로 두고,
/// 그 메모가 항상 위면 새 메모도 항상 위로 만든다. 그래야 새 메모가 그 메모 뒤에 숨지 않는다.
/// 색은 db::create_note가 순서대로 정한다.
/// 탭 창으로 볼 때 만든 메모도 바탕화면 자리를 받아 둔다. 포스트잇으로 돌아오면 그 자리에 뜬다.
fn create_note_record(app: &AppHandle, near: Option<&WebviewWindow>) -> Result<(String, WindowState)> {
    let (monitors, primary) = monitor_areas(app);
    let occupied: Vec<(i32, i32)> = if view_mode(app) == ViewMode::Tabs {
        let state = app.state::<AppState>();
        let visible = db::list_visible(&state.db())?;
        visible.into_iter().map(|(_, w)| (w.x, w.y)).collect()
    } else {
        app.webview_windows()
            .values()
            .filter(|w| note_id_from_label(w.label()).is_some())
            .filter_map(|w| w.outer_position().ok().map(|p| (p.x, p.y)))
            .collect()
    };

    let (base_x, base_y, scale) = match near.and_then(|w| {
        let p = w.outer_position().ok()?;
        Some((p.x, p.y, w.scale_factor().ok()?))
    }) {
        Some(found) => found,
        None => {
            let (x, y) = geometry::centered(geometry::DEFAULT_WIDTH, geometry::DEFAULT_HEIGHT, &primary);
            (x, y, primary.scale)
        }
    };

    // 높이는 기본 높이다. 너비만 누른 메모를 따른다.
    let width = near
        .filter(|w| note_id_from_label(w.label()).is_some())
        .and_then(|w| Some(geometry::new_note_width(w.inner_size().ok()?.width, w.scale_factor().ok()?)))
        .unwrap_or(geometry::DEFAULT_WIDTH);

    // 이미 같은 자리에 창이 있으면 한 칸씩 더 비켜난다.
    let first_step = if near.is_some() { 1 } else { 0 };
    let mut position = (base_x, base_y);
    for step in first_step..first_step + 20 {
        let (x, y) = geometry::offset_from(base_x, base_y, scale, step);
        position = geometry::ensure_visible(
            x,
            y,
            width,
            geometry::DEFAULT_HEIGHT,
            &monitors,
            &primary,
        );
        let taken = occupied
            .iter()
            .any(|&(ox, oy)| (ox - position.0).abs() <= 2 && (oy - position.1).abs() <= 2);
        if !taken {
            break;
        }
    }

    let id = uuid::Uuid::now_v7().to_string();
    let win = {
        let state = app.state::<AppState>();
        let mut conn = state.db();
        let always_on_top = match near.and_then(|w| note_id_from_label(w.label())) {
            Some(near_id) => db::get_window(&conn, near_id)?.is_some_and(|w| w.always_on_top),
            None => false,
        };
        let win = WindowState {
            x: position.0,
            y: position.1,
            width,
            height: geometry::DEFAULT_HEIGHT,
            is_visible: true,
            is_collapsed: false,
            always_on_top,
        };
        db::create_note(&mut conn, &id, now_ms(), &win)?;
        win
    };
    Ok((id, win))
}

/// 앱을 시작할 때 메모 창을 되살린다. 처음 실행이면 빈 메모 하나를 가운데에 띄운다.
/// 탭 창으로 보고 있었으면 탭 창을 연다.
pub async fn restore(app: &AppHandle) -> Result<()> {
    let first_run = {
        let state = app.state::<AppState>();
        let conn = state.db();
        db::get_setting(&conn, SETTING_INITIALIZED)?.is_none()
    };
    if first_run {
        // 창을 띄우지 못해도 처음 실행 표시는 남긴다. 그러지 않으면 켤 때마다 빈 메모가 하나씩 늘어난다.
        let created = create_note(app, None).await;
        let state = app.state::<AppState>();
        db::set_setting(&state.db(), SETTING_INITIALIZED, "1")?;
        return created;
    }
    if view_mode(app) == ViewMode::Tabs {
        return open_tabs_window(app, false).await;
    }
    open_visible_notes(app).await
}

/// 숨기지 않은 메모를 모두 띄운다.
async fn open_visible_notes(app: &AppHandle) -> Result<()> {
    let visible = {
        let state = app.state::<AppState>();
        let conn = state.db();
        db::list_visible(&conn)?
    };
    for (id, win) in visible {
        if let Err(e) = open_note_window(app, &id, &win, false).await {
            eprintln!("메모 창을 열 수 없습니다 ({id}): {e}");
        }
    }
    Ok(())
}

/// 숨긴 메모를 모두 띄우고, 최소화된 메모 창도 되돌린다. 탭 창으로 볼 때는 하지 않는다.
pub async fn show_all(app: &AppHandle) -> Result<()> {
    if view_mode(app) == ViewMode::Tabs {
        return Ok(());
    }
    for window in app.webview_windows().values() {
        if note_id_from_label(window.label()).is_some() {
            let _ = window.unminimize();
            let _ = window.show();
        }
    }
    let newly_visible = {
        let state = app.state::<AppState>();
        let mut conn = state.db();
        db::show_all(&mut conn)?
    };
    if !newly_visible.is_empty() {
        notify_notes_changed(app);
    }
    for (id, win) in newly_visible {
        if let Err(e) = open_note_window(app, &id, &win, false).await {
            eprintln!("메모 창을 열 수 없습니다 ({id}): {e}");
        }
    }
    Ok(())
}

/// 모든 메모 창에 숨기기를 요청한다. 각 창이 저장을 마친 뒤 스스로 숨는다.
pub fn hide_all(app: &AppHandle) {
    if view_mode(app) == ViewMode::Tabs {
        return;
    }
    let _ = app.emit(EVENT_HIDE_REQUEST, NoteRequest { label: None });
}

/// 접기와 펼치기. 접은 상태의 높이는 저장하지 않는다.
pub fn set_collapsed(window: &WebviewWindow, state: &AppState, collapsed: bool) -> Result<()> {
    let id = note_id_from_label(window.label()).ok_or(Error::NotANoteWindow)?;
    let scale = window.scale_factor()?;
    let width = window.inner_size()?.width as f64 / scale;
    if collapsed {
        db::set_collapsed(&state.db(), id, true)?;
        state.set_collapsed_flag(window.label(), true);
        window.set_resizable(false)?;
        window.set_min_size(Some(LogicalSize::new(geometry::MIN_WIDTH, geometry::HEADER_HEIGHT)))?;
        window.set_size(LogicalSize::new(width, geometry::HEADER_HEIGHT))?;
    } else {
        // 아직 쓰지 않은 펼친 높이가 있으면 먼저 저장한 뒤 읽는다.
        state.flush_bounds();
        let height = {
            let conn = state.db();
            db::set_collapsed(&conn, id, false)?;
            db::get_window(&conn, id)?.ok_or(Error::NoteNotFound)?.height
        };
        state.set_collapsed_flag(window.label(), false);
        window.set_min_size(Some(LogicalSize::new(geometry::MIN_WIDTH, geometry::MIN_HEIGHT)))?;
        window.set_size(LogicalSize::new(width, height.max(geometry::MIN_HEIGHT)))?;
        window.set_resizable(true)?;
        // 펼친 결과 화면 아래로 나가면 안으로 올린다.
        let app = window.app_handle();
        let (monitors, primary) = monitor_areas(app);
        let pos = window.outer_position()?;
        let (x, y) = geometry::ensure_visible(pos.x, pos.y, width, height, &monitors, &primary);
        if (x, y) != (pos.x, pos.y) {
            window.set_position(PhysicalPosition::new(x, y))?;
        }
    }
    Ok(())
}

fn is_editor(label: &str) -> bool {
    note_id_from_label(label).is_some() || label == TABS_LABEL
}

/// 저장 확인 결과.
/// 저장했다고 답한 창은 그 뒤로 입력을 잠그고 기다린다. 답한 뒤에 친 글자가 저장되지 않은 채
/// 창이 닫히거나 앱이 끝나지 않게 하려는 것이다. 창을 닫지 않기로 했으면 `release`로 풀어 준다.
pub struct FlushResult {
    request_id: u64,
    /// 저장에 실패했다고 답한 창의 라벨.
    pub failed: Vec<String>,
    /// 시간 안에 답하지 않은 창의 라벨.
    pub unanswered: Vec<String>,
}

impl FlushResult {
    pub fn all_saved(&self) -> bool {
        self.failed.is_empty() && self.unanswered.is_empty()
    }

    pub fn not_saved_count(&self) -> usize {
        self.failed.len() + self.unanswered.len()
    }

    /// 잠근 입력을 푼다. 화면은 시간이 지나도 스스로 푼다.
    pub fn release(&self, app: &AppHandle) {
        let _ = app.emit(EVENT_FLUSH_RELEASE, self.request_id);
    }
}

/// 저장 확인을 기다리는 시간.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(5);

/// 메모를 고치는 모든 창(메모 창, 탭 창)에 입력 중인 내용을 저장하라고 요청하고 응답을 기다린다.
/// 창이 응답하려면 이벤트 루프가 돌아야 하므로 별도 스레드에서 부른다.
pub fn flush_all_editors(app: &AppHandle, timeout: Duration) -> FlushResult {
    let state = app.state::<AppState>();
    let mut waiting: Vec<String> =
        app.webview_windows().keys().filter(|label| is_editor(label)).cloned().collect();
    let (request_id, replies) = state.register_flush();
    let mut result = FlushResult { request_id, failed: vec![], unanswered: vec![] };
    if !waiting.is_empty() && app.emit(EVENT_FLUSH_REQUEST, request_id).is_ok() {
        let deadline = Instant::now() + timeout;
        while !waiting.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            match replies.recv_timeout(left) {
                Ok(reply) => {
                    waiting.retain(|l| l != &reply.label);
                    if !reply.ok {
                        result.failed.push(reply.label);
                    }
                }
                Err(_) => break,
            }
        }
    }
    // 요청을 보내지 못했으면 아무 창도 답하지 않은 것으로 본다.
    result.unanswered = waiting;
    state.finish_flush(request_id);
    result
}

/// 보기 방식을 바꾼다. 열려 있는 창의 저장을 모두 확인한 뒤에만 창을 닫는다.
/// 저장에 실패했거나 답이 없는 창이 있으면 바꾸지 않는다. 끝나면 트레이 메뉴를 맞춘다.
pub fn switch_view_mode(app: &AppHandle, target: ViewMode) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        {
            let mut switching = lock(&state.switching);
            if *switching || *lock(&state.quitting) {
                drop(switching);
                crate::tray::sync(&app);
                return;
            }
            *switching = true;
        }
        if let Err(e) = switch_now(&app, target) {
            eprintln!("보기 방식을 바꾸지 못했습니다: {e}");
        }
        *lock(&state.switching) = false;
        crate::tray::sync(&app);
    });
}

fn switch_now(app: &AppHandle, target: ViewMode) -> Result<()> {
    let state = app.state::<AppState>();
    if state.view_mode() == target {
        return Ok(());
    }
    let flush = flush_all_editors(app, FLUSH_TIMEOUT);
    if !flush.all_saved() {
        eprintln!("저장을 확인하지 못한 창이 있어 보기 방식을 바꾸지 않습니다: {}개", flush.not_saved_count());
        flush.release(app);
        return Ok(());
    }
    let switched = switch_windows(app, target);
    // 바꾸다 실패해서 남은 창이 있으면 다시 쓸 수 있게 한다. 닫힌 창에는 아무 일도 없다.
    flush.release(app);
    switched
}

/// 저장을 확인한 뒤 창을 닫고 새 방식의 창을 연다.
fn switch_windows(app: &AppHandle, target: ViewMode) -> Result<()> {
    let state = app.state::<AppState>();
    state.flush_bounds();
    match target {
        ViewMode::Tabs => {
            // 방식을 먼저 바꿔서, 닫는 동안 어떤 조작으로도 포스트잇 창이 다시 뜨지 않게 한다.
            // 숨김, 위치, 크기는 DB에 그대로 둔다. 포스트잇으로 돌아오면 같은 자리에 뜬다.
            state.set_view_mode(ViewMode::Tabs)?;
            for (label, window) in app.webview_windows() {
                if note_id_from_label(&label).is_some() {
                    let _ = window.destroy();
                }
            }
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = open_tabs_window(&app, true).await {
                    eprintln!("탭 창을 열 수 없습니다: {e}");
                }
            });
        }
        ViewMode::Sticky => {
            save_tabs_bounds(app);
            state.set_view_mode(ViewMode::Sticky)?;
            if let Some(window) = app.get_webview_window(TABS_LABEL) {
                let _ = window.destroy();
            }
            // 빈 메모를 지우지 못해도 메모 창은 띄운다. 창이 하나도 없는 채로 두지 않는다.
            if let Err(e) = discard_blank_notes(app) {
                eprintln!("빈 메모를 정리하지 못했습니다: {e}");
            }
            notify_list(app);
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = open_visible_notes(&app).await {
                    eprintln!("메모 창을 열 수 없습니다: {e}");
                }
            });
        }
    }
    Ok(())
}

/// 백업에서 복원한다. 모든 창의 저장을 확인한 뒤 메모 창과 탭 창을 닫고, DB를 바꾸고, 다시 연다.
/// 저장을 확인하지 못한 창이 있으면 아무것도 바꾸지 않는다. 창이 응답해야 하므로 별도 스레드에서 부른다.
pub fn restore_backup(app: &AppHandle, name: &str) -> Result<()> {
    let state = app.state::<AppState>();
    // 보기 방식 바꾸기, 종료와 겹치지 않게 한다.
    {
        let mut switching = lock(&state.switching);
        if *switching || *lock(&state.quitting) {
            return Err(Error::Busy);
        }
        *switching = true;
    }
    let result = restore_now(app, name);
    *lock(&state.switching) = false;
    crate::tray::sync(app);
    result
}

fn restore_now(app: &AppHandle, name: &str) -> Result<()> {
    let state = app.state::<AppState>();
    let source = crate::backup::resolve(state.backup_dir(), name)?;
    // 창을 닫기 전에 확인한다. 쓸 수 없는 백업이면 아무것도 바꾸지 않는다.
    db::check_backup(&source)?;

    let flush = flush_all_editors(app, FLUSH_TIMEOUT);
    if !flush.all_saved() {
        flush.release(app);
        return Err(Error::NotSaved);
    }
    save_tabs_bounds(app);
    state.set_restoring(true);
    let editors: Vec<String> = app.webview_windows().keys().filter(|l| is_editor(l)).cloned().collect();
    for label in &editors {
        if let Some(window) = app.get_webview_window(label) {
            let _ = window.destroy();
        }
    }
    wait_until_closed(app, &editors);
    // 창이 닫히며 보낸 위치를 옛 DB에 먼저 쓴다. 복원한 DB에 옛 위치가 덮어쓰이지 않게 한다.
    state.flush_bounds();

    let restored = state.restore_db(&source);
    state.set_restoring(false);
    flush.release(app);
    notify_list(app);
    // 성공했든 아니든 창을 다시 연다. 실패했으면 DB는 그대로라 같은 창이 다시 뜬다.
    let reopen = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = restore(&reopen).await {
            eprintln!("메모 창을 다시 열 수 없습니다: {e}");
        }
    });
    restored
}

/// 닫으라고 한 창이 정말 없어질 때까지 기다린다. 없어지기 전에 같은 이름으로 열면 사라질 창을 다시 쓰게 된다.
fn wait_until_closed(app: &AppHandle, labels: &[String]) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while labels.iter().any(|l| app.get_webview_window(l).is_some()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// 트레이의 "종료". 모든 메모의 저장을 확인한 뒤 끝낸다.
/// 저장에 실패했거나 답하지 않은 창이 있으면 끝내지 않는다. 저장에 실패한 메모 창에는 오류가 표시된다.
pub fn quit(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        {
            let mut quitting = lock(&state.quitting);
            // 보기 방식을 바꾸거나 복원하는 중에는 끝내지 않는다. 끝난 뒤 다시 누르면 된다.
            if *quitting || *lock(&state.switching) {
                return;
            }
            *quitting = true;
        }
        let flush = flush_all_editors(&app, FLUSH_TIMEOUT);
        if flush.all_saved() {
            state.flush_bounds();
            save_tabs_bounds(&app);
            app.exit(0);
        } else {
            eprintln!("저장을 확인하지 못한 창이 있어 종료하지 않습니다: {}개", flush.not_saved_count());
            *lock(&state.quitting) = false;
            flush.release(&app);
        }
    });
}

/// 모든 창의 이벤트. 메모 창의 위치와 크기를 저장하고 닫기를 숨기기로 바꾼다.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let label = window.label();
    if label == TABS_LABEL {
        match event {
            // 바로 닫지 않고 화면에 저장을 맡긴다. 화면이 저장한 뒤 tabs_close를 부른다.
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = window.app_handle().emit_to(
                    TABS_LABEL,
                    EVENT_HIDE_REQUEST,
                    NoteRequest { label: Some(TABS_LABEL.to_string()) },
                );
            }
            WindowEvent::Destroyed => window.state::<AppState>().forget_window(label),
            _ => {}
        }
        return;
    }
    let Some(id) = note_id_from_label(label) else { return };
    let state = window.state::<AppState>();
    match event {
        WindowEvent::Moved(_) | WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
            let (Ok(pos), Ok(size), Ok(scale)) =
                (window.outer_position(), window.inner_size(), window.scale_factor())
            else {
                return;
            };
            let collapsed = state.is_collapsed(label);
            if let Some(bounds) =
                geometry::bounds_to_store(pos.x, pos.y, size.width, size.height, scale, collapsed)
            {
                state.queue_bounds(id, bounds);
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            // Alt+F4 등. 바로 닫지 않고 화면에 저장 후 숨기기를 맡긴다.
            api.prevent_close();
            let _ = window.emit(EVENT_HIDE_REQUEST, NoteRequest { label: Some(label.to_string()) });
        }
        WindowEvent::Destroyed => state.forget_window(label),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_labels_round_trip() {
        let label = note_label("0192-abc");
        assert_eq!(label, "note-0192-abc");
        assert_eq!(note_id_from_label(&label), Some("0192-abc"));
        assert_eq!(note_id_from_label("note-"), None);
        assert_eq!(note_id_from_label("list"), None);
        assert_eq!(note_id_from_label(TABS_LABEL), None);
        assert!(is_editor(&label));
        assert!(is_editor(TABS_LABEL));
        assert!(!is_editor(LIST_LABEL));
    }
}
