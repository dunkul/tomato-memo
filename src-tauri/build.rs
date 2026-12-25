fn main() {
    // 앱 명령마다 권한을 만들어, 창마다 필요한 명령만 열 수 있게 한다.
    let manifest = tauri_build::AppManifest::new().commands(&[
        "get_note",
        "window_ready",
        "save_content",
        "set_color",
        "set_always_on_top",
        "set_collapsed",
        "hide_note",
        "create_note_near",
        "flush_done",
        "trash_note",
        "show_note_menu",
        "list_notes",
        "open_note",
        "restore_note",
        "purge_note",
        "export_notes",
        "list_backups",
        "restore_backup",
        "backup_now",
        "open_backup_folder",
        "get_autostart",
        "set_autostart",
        "tabs_list",
        "tabs_get_note",
        "tabs_save",
        "tabs_select",
        "tabs_create",
        "tabs_set_color",
        "tabs_trash",
        "tabs_menu",
        "tabs_close",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri build script failed");
}
