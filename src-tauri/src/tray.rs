//! 트레이 아이콘과 메뉴.
//! 메뉴 이벤트 핸들러 안에서는 창을 만들지 않고 비동기 작업으로 넘긴다.

use crate::windows;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::AppHandle;

const NEW_NOTE: &str = "new-note";
const SHOW_ALL: &str = "show-all";
const HIDE_ALL: &str = "hide-all";
const QUIT: &str = "quit";

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    // "메모 목록"과 "설정"은 3단계에서 목록 창과 함께 넣는다.
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, NEW_NOTE, "새 메모", true, None::<&str>)?,
            &MenuItem::with_id(app, SHOW_ALL, "모두 보이기", true, None::<&str>)?,
            &MenuItem::with_id(app, HIDE_ALL, "모두 숨기기", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, QUIT, "종료", true, None::<&str>)?,
        ],
    )?;

    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("토마토메모")
        .menu(&menu)
        // 왼쪽 클릭은 3단계에서 목록 창 열기로 바꾼다. 그때까지는 메뉴를 띄운다.
        .show_menu_on_left_click(true)
        .on_menu_event(on_menu_event);
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    let app = app.clone();
    match event.id().as_ref() {
        NEW_NOTE => {
            tauri::async_runtime::spawn(async move {
                if let Err(e) = windows::create_note(&app, None).await {
                    eprintln!("새 메모를 만들 수 없습니다: {e}");
                }
            });
        }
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
