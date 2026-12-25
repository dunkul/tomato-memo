//! 트레이 아이콘과 메뉴, 앱의 모든 메뉴 이벤트.
//! 메뉴와 트레이 이벤트 핸들러 안에서는 창을 만들지 않고 비동기 작업으로 넘긴다.

use crate::db::ViewMode;
use crate::state::AppState;
use crate::windows;
use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

const NEW_NOTE: &str = "new-note";
const OPEN_LIST: &str = "open-list";
const SHOW_ALL: &str = "show-all";
const HIDE_ALL: &str = "hide-all";
const VIEW_TABS: &str = "view-tabs";
const SETTINGS: &str = "settings";
const QUIT: &str = "quit";

/// 보기 방식에 따라 바뀌는 메뉴 항목.
struct TrayItems {
    view_tabs: CheckMenuItem<tauri::Wry>,
    show_all: MenuItem<tauri::Wry>,
    hide_all: MenuItem<tauri::Wry>,
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let items = TrayItems {
        view_tabs: CheckMenuItem::with_id(app, VIEW_TABS, "탭 창으로 보기", true, false, None::<&str>)?,
        show_all: MenuItem::with_id(app, SHOW_ALL, "모두 보이기", true, None::<&str>)?,
        hide_all: MenuItem::with_id(app, HIDE_ALL, "모두 숨기기", true, None::<&str>)?,
    };
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, NEW_NOTE, "새 메모", true, None::<&str>)?,
            &MenuItem::with_id(app, OPEN_LIST, "메모 목록", true, None::<&str>)?,
            &items.show_all,
            &items.hide_all,
            &PredefinedMenuItem::separator(app)?,
            &items.view_tabs,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, SETTINGS, "설정", true, None::<&str>)?,
            &MenuItem::with_id(app, QUIT, "종료", true, None::<&str>)?,
        ],
    )?;
    app.manage(items);
    sync(app);

    // 메뉴 이벤트는 lib.rs에서 등록한 on_menu_event가 모두 받는다.
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("토마토메모")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(on_tray_icon_event);
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn on_tray_icon_event(tray: &TrayIcon, event: TrayIconEvent) {
    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } =
        event
    {
        open_main(tray.app_handle());
    }
}

/// 트레이 메뉴를 지금 보기 방식에 맞춘다. 체크 항목은 누르면 스스로 바뀌므로 바꾸기에 실패해도 다시 맞춘다.
pub fn sync(app: &AppHandle) {
    let Some(items) = app.try_state::<TrayItems>() else { return };
    let tabs = app.state::<AppState>().view_mode() == ViewMode::Tabs;
    let _ = items.view_tabs.set_checked(tabs);
    let _ = items.show_all.set_enabled(!tabs);
    let _ = items.hide_all.set_enabled(!tabs);
}

/// 트레이 왼쪽 클릭과 다시 실행. 포스트잇으로 볼 때는 목록 창, 탭 창으로 볼 때는 탭 창을 연다.
pub fn open_main(app: &AppHandle) {
    if app.state::<AppState>().view_mode() == ViewMode::Sticky {
        open_list(app);
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = windows::open_tabs_window(&app, true).await {
            eprintln!("탭 창을 열 수 없습니다: {e}");
        }
    });
}

pub fn open_list(app: &AppHandle) {
    open_list_tab(app, None);
}

/// 목록 창을 `tab` 탭으로 연다. 없으면 지금 탭 그대로다.
fn open_list_tab(app: &AppHandle, tab: Option<&'static str>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = windows::open_list_window(&app, tab).await {
            eprintln!("목록 창을 열 수 없습니다: {e}");
        }
    });
}

/// 트레이 메뉴, 메모 창과 탭 우클릭 메뉴의 이벤트. 앱 전체에서 한 곳에서만 받는다.
pub fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    let id = event.id().as_ref();
    if let Some(label) = id.strip_prefix(windows::NOTE_DELETE_MENU_PREFIX) {
        windows::request_delete(app, label);
        return;
    }
    if let Some(rest) = id.strip_prefix(windows::TABS_MENU_PREFIX) {
        windows::handle_tabs_menu(app, rest);
        return;
    }
    let app = app.clone();
    match id {
        NEW_NOTE => {
            tauri::async_runtime::spawn(async move {
                if let Err(e) = windows::create_note(&app, None).await {
                    eprintln!("새 메모를 만들 수 없습니다: {e}");
                }
            });
        }
        OPEN_LIST => open_list(&app),
        SHOW_ALL => {
            tauri::async_runtime::spawn(async move {
                if let Err(e) = windows::show_all(&app).await {
                    eprintln!("메모를 띄울 수 없습니다: {e}");
                }
            });
        }
        HIDE_ALL => windows::hide_all(&app),
        VIEW_TABS => {
            let target = match app.state::<AppState>().view_mode() {
                ViewMode::Sticky => ViewMode::Tabs,
                ViewMode::Tabs => ViewMode::Sticky,
            };
            windows::switch_view_mode(&app, target);
        }
        SETTINGS => open_list_tab(&app, Some(windows::LIST_TAB_SETTINGS)),
        QUIT => windows::quit(&app),
        _ => {}
    }
}
