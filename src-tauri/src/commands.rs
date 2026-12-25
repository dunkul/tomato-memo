//! 화면에서 부르는 명령. 메모 창은 자기 라벨로 정해지는 메모만 다룰 수 있다.
//! 모든 명령은 async로 두어 메인 스레드를 막지 않는다.

use crate::db::{self, HideOutcome, Note, WindowState};
use crate::error::{Error, Result};
use crate::state::{AppState, FlushReply};
use crate::windows::{self, note_id_from_label, now_ms};
use serde::Serialize;
use tauri::{AppHandle, State, WebviewWindow};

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

/// 화면을 다 그렸다는 알림. 이때 창을 보인다.
#[tauri::command]
pub async fn note_ready(window: WebviewWindow, state: State<'_, AppState>) -> Result<()> {
    windows::show_when_ready(&window, &state)
}

#[tauri::command]
pub async fn save_content(
    window: WebviewWindow,
    state: State<'_, AppState>,
    content: String,
) -> Result<i64> {
    let id = note_id(&window)?;
    db::save_content(&state.db(), &id, &content, now_ms())
}

#[tauri::command]
pub async fn set_color(
    window: WebviewWindow,
    state: State<'_, AppState>,
    color: String,
) -> Result<i64> {
    let id = note_id(&window)?;
    db::set_color(&state.db(), &id, &color, now_ms())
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
    window.destroy()?;
    Ok(())
}

#[tauri::command]
pub async fn create_note_near(app: AppHandle, window: WebviewWindow) -> Result<()> {
    windows::create_note(&app, Some(&window)).await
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
