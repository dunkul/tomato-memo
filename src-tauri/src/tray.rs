//! 트레이 아이콘과 메뉴, 앱의 모든 메뉴 이벤트.
//! 메뉴와 트레이 이벤트 핸들러 안에서는 창을 만들지 않고 비동기 작업으로 넘긴다.

use crate::windows;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::AppHandle;

const NEW_NOTE: &str = "new-note";
const OPEN_LIST: &str = "open-list";
const SHOW_ALL: &str = "show-all";
const HIDE_ALL: &str = "hide-all";
const QUIT: &str = "quit";

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    // "설정"은 4단계에서 설정 화면과 함께 넣는다.
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, NEW_NOTE, "새 메모", true, None::<&str>)?,
            &MenuItem::with_id(app, OPEN_LIST, "메모 목록", true, None::<&str>)?,
            &MenuItem::with_id(app, SHOW_ALL, "모두 보이기", true, None::<&str>)?,
            &MenuItem::with_id(app, HIDE_ALL, "모두 숨기기", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, QUIT, "종료", true, None::<&str>)?,
        ],
    )?;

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
        open_list(tray.app_handle());
    }
}

pub fn open_list(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = windows::open_list_window(&app).await {
            eprintln!("목록 창을 열 수 없습니다: {e}");
        }
    });
}

/// 트레이 메뉴와 메모 창 우클릭 메뉴의 이벤트. 앱 전체에서 한 곳에서만 받는다.
pub fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    let id = event.id().as_ref();
    if let Some(label) = id.strip_prefix(windows::NOTE_DELETE_MENU_PREFIX) {
        windows::request_delete(app, label);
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
        QUIT => windows::quit(&app),
        _ => {}
    }
}
