mod backup;
mod commands;
mod db;
mod error;
mod export;
mod geometry;
mod platform;
mod state;
mod tray;
mod windows;

use state::AppState;
use tauri::{Manager, RunEvent};

const DB_FILE: &str = "tomato-memo.db";
const BACKUP_DIR: &str = "backups";

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        // 중복 실행 방지는 다른 플러그인보다 먼저 등록한다. 다시 실행하면 기존 앱의 목록 창이나 탭 창을 연다.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| tray::open_main(app)))
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let identifier = &app.config().identifier;
            // 개발 빌드가 실제 메모를 건드리지 않게 한다.
            if cfg!(debug_assertions) && !identifier.ends_with(".dev") {
                return Err(format!(
                    "개발 빌드는 개발용 식별자로 실행해야 합니다 (현재: {identifier}). `npm run app:dev`로 실행하세요."
                )
                .into());
            }
            let data_dir = app.path().app_data_dir()?;
            let backup_dir = data_dir.join(BACKUP_DIR);
            let conn = db::open(&data_dir.join(DB_FILE), &backup_dir, windows::now_ms())?;
            match db::purge_expired(&conn, windows::now_ms()) {
                Ok(0) => {}
                Ok(n) => eprintln!("휴지통에서 30일 지난 메모 {n}개를 정리했습니다"),
                Err(e) => eprintln!("휴지통을 정리하지 못했습니다: {e}"),
            }
            let view_mode = db::view_mode(&conn)?;
            app.manage(AppState::new(conn, view_mode, backup_dir));
            // 창을 띄우기 전에 오늘 백업을 만든다. 오늘 것이 이미 있으면 바로 넘어간다.
            app.state::<AppState>().backup_if_due();
            tray::create(app.handle())?;
            platform::refresh_autostart(identifier);

            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = windows::restore(&handle).await {
                    eprintln!("메모를 되살릴 수 없습니다: {e}");
                }
            });
            Ok(())
        })
        .on_window_event(windows::on_window_event)
        .on_menu_event(tray::on_menu_event)
        .invoke_handler(tauri::generate_handler![
            commands::get_note,
            commands::window_ready,
            commands::save_content,
            commands::set_color,
            commands::set_always_on_top,
            commands::set_collapsed,
            commands::hide_note,
            commands::create_note_near,
            commands::flush_done,
            commands::trash_note,
            commands::show_note_menu,
            commands::list_notes,
            commands::open_note,
            commands::restore_note,
            commands::purge_note,
            commands::export_notes,
            commands::list_backups,
            commands::restore_backup,
            commands::backup_now,
            commands::open_backup_folder,
            commands::get_autostart,
            commands::set_autostart,
            commands::tabs_list,
            commands::tabs_get_note,
            commands::tabs_save,
            commands::tabs_select,
            commands::tabs_create,
            commands::tabs_set_color,
            commands::tabs_trash,
            commands::tabs_menu,
            commands::tabs_close,
        ])
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            // 오류 문구에는 메모 내용이 들어가지 않는다(error.rs).
            platform::show_fatal_error(&format!("토마토메모를 시작할 수 없습니다.\n\n{e}"));
            std::process::exit(1);
        }
    };

    app.run(|app, event| match event {
        // 마지막 창이 닫혀도 트레이에 남는다. 트레이의 "종료"만 code를 넣어 끝낸다.
        RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
        RunEvent::Exit => {
            if let Some(state) = app.try_state::<AppState>() {
                // 창 위치를 다 쓴 뒤에 WAL을 DB 파일로 옮긴다.
                state.flush_bounds();
                state.checkpoint();
            }
        }
        _ => {}
    });
}
