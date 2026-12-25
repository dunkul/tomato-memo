//! 화면에서 부르는 명령. 메모 창은 자기 라벨로 정해지는 메모만 다룰 수 있다.
//! 어느 창이 어느 명령을 부를 수 있는지는 capabilities/에서 정한다.
//! 모든 명령은 async로 두어 메인 스레드를 막지 않는다.

use crate::db::{self, HideOutcome, Note, NoteSummary, TabSummary, TrashOutcome, WindowState};
use crate::error::{Error, Result};
use crate::export;
use crate::state::{AppState, FlushReply};
use crate::windows::{self, note_id_from_label, notify_list, notify_notes_changed, now_ms, TABS_LABEL};
use serde::Serialize;
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteView {
    pub note: Note,
    pub window: WindowState,
}

fn note_id(window: &WebviewWindow) -> Result<String> {
    note_id_from_label(window.label())
        .map(str::to_string)
        .ok_or(Error::NotANoteWindow)
}

#[tauri::command]
pub async fn get_note(window: WebviewWindow, state: State<'_, AppState>) -> Result<NoteView> {
    let id = note_id(&window)?;
    let conn = state.db();
    let note = db::get_note(&conn, &id)?.ok_or(Error::NoteNotFound)?;
    let window = db::get_window(&conn, &id)?.ok_or(Error::NoteNotFound)?;
    Ok(NoteView { note, window })
}

/// 화면을 다 그렸다는 알림. 이때 창을 보인다. 메모 창과 목록 창이 함께 쓴다.
#[tauri::command]
pub async fn window_ready(window: WebviewWindow, state: State<'_, AppState>) -> Result<()> {
    windows::show_when_ready(&window, &state)
}

#[tauri::command]
pub async fn save_content(
    window: WebviewWindow,
    state: State<'_, AppState>,
    content: String,
) -> Result<i64> {
    let id = note_id(&window)?;
    let revision = db::save_content(&state.db(), &id, &content, now_ms())?;
    notify_notes_changed(window.app_handle());
    // 날짜가 바뀐 뒤 처음 저장하면 백업한다.
    state.backup_if_due();
    Ok(revision)
}

#[tauri::command]
pub async fn set_color(
    window: WebviewWindow,
    state: State<'_, AppState>,
    color: String,
) -> Result<i64> {
    let id = note_id(&window)?;
    let revision = db::set_color(&state.db(), &id, &color, now_ms())?;
    notify_notes_changed(window.app_handle());
    Ok(revision)
}

#[tauri::command]
pub async fn set_always_on_top(
    window: WebviewWindow,
    state: State<'_, AppState>,
    value: bool,
) -> Result<()> {
    let id = note_id(&window)?;
    db::set_always_on_top(&state.db(), &id, value)?;
    window.set_always_on_top(value)?;
    Ok(())
}

#[tauri::command]
pub async fn set_collapsed(
    window: WebviewWindow,
    state: State<'_, AppState>,
    value: bool,
) -> Result<()> {
    windows::set_collapsed(&window, &state, value)
}

/// 메모를 숨기고 창을 닫는다. 화면은 저장을 마친 뒤에 부른다.
/// 내용이 공백뿐이면 휴지통을 거치지 않고 지운다.
#[tauri::command]
pub async fn hide_note(window: WebviewWindow, state: State<'_, AppState>) -> Result<()> {
    let id = note_id(&window)?;
    let outcome = {
        let mut conn = state.db();
        db::hide_note(&mut conn, &id)?
    };
    if outcome == HideOutcome::Discarded {
        state.forget_bounds(&id);
    } else {
        state.flush_bounds();
    }
    notify_notes_changed(window.app_handle());
    window.destroy()?;
    Ok(())
}

/// 메모를 휴지통으로 보내고 창을 닫는다. 화면은 저장을 마친 뒤에 부른다.
/// 확인 창은 띄우지 않는다. 내용이 공백뿐이면 휴지통을 거치지 않고 지운다.
#[tauri::command]
pub async fn trash_note(window: WebviewWindow, state: State<'_, AppState>) -> Result<()> {
    let id = note_id(&window)?;
    // 창 위치를 먼저 저장해야 복원할 때 같은 자리에 뜬다.
    state.flush_bounds();
    let outcome = {
        let mut conn = state.db();
        db::trash_note(&mut conn, &id, now_ms())?
    };
    if outcome == TrashOutcome::Discarded {
        state.forget_bounds(&id);
    }
    notify_notes_changed(window.app_handle());
    window.destroy()?;
    Ok(())
}

#[tauri::command]
pub async fn show_note_menu(window: WebviewWindow) -> Result<()> {
    windows::show_note_menu(&window)
}

#[tauri::command]
pub async fn list_notes(
    state: State<'_, AppState>,
    query: String,
    trash: bool,
) -> Result<Vec<NoteSummary>> {
    db::list_notes(&state.db(), &query, trash)
}

#[tauri::command]
pub async fn open_note(app: AppHandle, id: String) -> Result<()> {
    windows::open_note(&app, &id).await
}

/// 휴지통의 메모를 되살린다. 휴지통에 넣기 전에 바탕화면에 있던 메모면 같은 자리에 다시 띄운다.
#[tauri::command]
pub async fn restore_note(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<()> {
    let reopen = db::restore_note(&state.db(), &id)?;
    notify_notes_changed(&app);
    if let Some(win) = reopen {
        windows::open_note_window(&app, &id, &win, false).await?;
    }
    Ok(())
}

/// 휴지통의 메모를 영구 삭제한다. 확인 창에서 삭제를 고른 경우에만 지우고 `true`를 돌려준다.
/// 설정 화면의 "지금 백업".
#[tauri::command]
pub async fn backup_now(state: State<'_, AppState>) -> Result<()> {
    state.backup_now()
}

/// 백업 폴더를 탐색기로 연다. 아직 없으면 만든다.
#[tauri::command]
pub async fn open_backup_folder(state: State<'_, AppState>) -> Result<()> {
    std::fs::create_dir_all(state.backup_dir())?;
    crate::platform::open_folder(state.backup_dir())?;
    Ok(())
}

/// 자동 실행에 쓰는 이름. 개발 빌드와 배포 빌드가 서로 덮어쓰지 않게 앱 식별자를 쓴다.
fn autostart_name(app: &AppHandle) -> String {
    app.config().identifier.clone()
}

#[tauri::command]
pub async fn get_autostart(app: AppHandle) -> Result<bool> {
    Ok(crate::platform::autostart_enabled(&autostart_name(&app)))
}

/// Windows에 로그인할 때 자동으로 실행할지 정한다.
#[tauri::command]
pub async fn set_autostart(app: AppHandle, enabled: bool) -> Result<()> {
    crate::platform::set_autostart(&autostart_name(&app), enabled)?;
    Ok(())
}

/// 복원할 수 있는 백업. 최근 것부터.
#[tauri::command]
pub async fn list_backups(state: State<'_, AppState>) -> Result<Vec<crate::backup::BackupFile>> {
    crate::backup::restorable(state.backup_dir())
}

/// 고른 백업으로 모든 메모를 되돌린다. 확인 창에서 "되돌리기"를 고른 경우에만 하고 `true`를 돌려준다.
#[tauri::command]
pub async fn restore_backup(app: AppHandle, window: WebviewWindow, name: String) -> Result<bool> {
    const RESTORE: &str = "되돌리기";
    // 첫 버튼이 기본 버튼이 되므로 "취소"를 앞에 둔다.
    let answer = window
        .dialog()
        .message(
            "이 백업의 상태로 모든 메모를 되돌릴까요?\n\n\
             지금 상태는 따로 백업해 두므로 다시 되돌릴 수 있습니다.\n\
             메모 창은 잠시 닫혔다가 다시 열립니다.",
        )
        .title("백업에서 복원")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom("취소".into(), RESTORE.into()))
        .parent(&window)
        .blocking_show_with_result();
    if !matches!(&answer, MessageDialogResult::Custom(label) if label == RESTORE) {
        return Ok(false);
    }
    // 창의 저장 확인을 기다리는 동안 다른 명령을 막지 않게 따로 돌린다.
    tauri::async_runtime::spawn_blocking(move || windows::restore_backup(&app, &name)).await??;
    Ok(true)
}

/// 내보낸 결과. 화면에 알린다.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub folder: String,
    pub written: usize,
    pub failed: usize,
}

/// 모든 메모를 글자 파일로 내보낸다. 폴더를 고르지 않았으면 `None`이다.
#[tauri::command]
pub async fn export_notes(window: WebviewWindow, state: State<'_, AppState>) -> Result<Option<ExportResult>> {
    let picked = window
        .dialog()
        .file()
        .set_title("메모를 내보낼 폴더")
        .set_parent(&window)
        .blocking_pick_folder();
    let Some(picked) = picked else { return Ok(None) };
    let parent = picked.into_path().map_err(|_| Error::InvalidInput("고른 폴더의 경로를 읽을 수 없습니다"))?;
    let notes = db::all_notes(&state.db())?;
    let report = export::export(&notes, &parent, crate::platform::local_time(now_ms()))?;
    // 내보낸 폴더를 바로 보여 준다. 열지 못해도 내보내기는 끝났다.
    if let Err(e) = crate::platform::open_folder(&report.folder) {
        eprintln!("내보낸 폴더를 열지 못했습니다: {e}");
    }
    Ok(Some(ExportResult {
        folder: report.folder.display().to_string(),
        written: report.written,
        failed: report.failed,
    }))
}

#[tauri::command]
pub async fn purge_note(
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
) -> Result<bool> {
    const PURGE: &str = "영구 삭제";
    let title = db::trashed_title(&state.db(), &id)?.ok_or(Error::NoteNotFound)?;
    // 첫 버튼이 기본 버튼이 되므로 "취소"를 앞에 둔다. Enter, Esc, 창 닫기는 모두 취소가 된다.
    // "영구 삭제" 버튼을 직접 누른 경우에만 지운다.
    let result = window
        .dialog()
        .message(format!("“{title}” 메모를 영구 삭제할까요?\n되돌릴 수 없습니다."))
        .title(PURGE)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom("취소".into(), PURGE.into()))
        .parent(&window)
        .blocking_show_with_result();
    let confirmed = matches!(&result, MessageDialogResult::Custom(label) if label == PURGE);
    if !confirmed {
        return Ok(false);
    }
    db::purge_note(&state.db(), &id)?;
    notify_notes_changed(window.app_handle());
    Ok(true)
}

#[tauri::command]
pub async fn create_note_near(app: AppHandle, window: WebviewWindow) -> Result<()> {
    windows::create_note(&app, Some(&window)).await
}

// ---- 탭 창 ----
// 탭 창은 여러 메모를 다루므로 메모 id를 받는다. 탭 창에서만 부를 수 있다.

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabsView {
    pub tabs: Vec<TabSummary>,
    /// 처음 열 탭. 지난번에 고른 탭이 없으면 첫 탭이다.
    pub selected: Option<String>,
}

fn ensure_tabs(window: &WebviewWindow) -> Result<()> {
    if window.label() == TABS_LABEL {
        Ok(())
    } else {
        Err(Error::NotATabsWindow)
    }
}

#[tauri::command]
pub async fn tabs_list(window: WebviewWindow, state: State<'_, AppState>) -> Result<TabsView> {
    ensure_tabs(&window)?;
    let conn = state.db();
    let tabs = db::list_tabs(&conn)?;
    let selected = db::get_setting(&conn, db::SETTING_TABS_SELECTED)?
        .filter(|id| tabs.iter().any(|t| &t.id == id))
        .or_else(|| tabs.first().map(|t| t.id.clone()));
    Ok(TabsView { tabs, selected })
}

#[tauri::command]
pub async fn tabs_get_note(window: WebviewWindow, state: State<'_, AppState>, id: String) -> Result<Note> {
    ensure_tabs(&window)?;
    db::get_note(&state.db(), &id)?.ok_or(Error::NoteNotFound)
}

#[tauri::command]
pub async fn tabs_save(
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
    content: String,
) -> Result<i64> {
    ensure_tabs(&window)?;
    let revision = db::save_content(&state.db(), &id, &content, now_ms())?;
    notify_list(window.app_handle());
    // 날짜가 바뀐 뒤 처음 저장하면 백업한다.
    state.backup_if_due();
    Ok(revision)
}

/// 고른 탭을 기억한다. 다음에 탭 창을 열면 이 탭이 열린다.
#[tauri::command]
pub async fn tabs_select(window: WebviewWindow, state: State<'_, AppState>, id: String) -> Result<()> {
    ensure_tabs(&window)?;
    db::set_setting(&state.db(), db::SETTING_TABS_SELECTED, &id)
}

/// 새 메모를 만들고 그 id를 돌려준다.
#[tauri::command]
pub async fn tabs_create(app: AppHandle, window: WebviewWindow) -> Result<String> {
    ensure_tabs(&window)?;
    windows::create_tab_note(&app)
}

#[tauri::command]
pub async fn tabs_set_color(
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
    color: String,
) -> Result<i64> {
    ensure_tabs(&window)?;
    let revision = db::set_color(&state.db(), &id, &color, now_ms())?;
    notify_list(window.app_handle());
    Ok(revision)
}

/// 메모를 휴지통으로 보낸다. 화면은 그 탭의 저장을 마친 뒤 부른다. 내용이 공백뿐이면 바로 지운다.
#[tauri::command]
pub async fn tabs_trash(window: WebviewWindow, state: State<'_, AppState>, id: String) -> Result<()> {
    ensure_tabs(&window)?;
    let outcome = {
        let mut conn = state.db();
        db::trash_note(&mut conn, &id, now_ms())?
    };
    if outcome == TrashOutcome::Discarded {
        state.forget_bounds(&id);
    }
    notify_list(window.app_handle());
    Ok(())
}

#[tauri::command]
pub async fn tabs_menu(window: WebviewWindow, id: String) -> Result<()> {
    ensure_tabs(&window)?;
    windows::show_tabs_menu(&window, &id)
}

/// 탭 창을 닫는다. 화면은 저장을 마친 뒤 부른다.
#[tauri::command]
pub async fn tabs_close(app: AppHandle, window: WebviewWindow) -> Result<()> {
    ensure_tabs(&window)?;
    windows::close_tabs_window(&app)
}

/// 저장 확인 요청에 대한 응답.
#[tauri::command]
pub async fn flush_done(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request_id: u64,
    ok: bool,
) -> Result<()> {
    state.reply_flush(request_id, FlushReply { label: window.label().to_string(), ok });
    Ok(())
}
