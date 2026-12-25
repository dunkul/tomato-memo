//! OS별 코드. 다른 곳에서는 이 모듈의 함수만 부른다.

use tauri::{Manager, WebviewWindow};

#[cfg(windows)]
mod windows;

/// 메모 창을 끌 때 다른 메모 가장자리에 붙게 한다(자석 정렬).
#[cfg(windows)]
pub fn attach_magnet(window: &WebviewWindow) {
    let Ok(hwnd) = window.hwnd() else { return };
    let raw = hwnd.0 as isize;
    // 창 서브클래스는 창을 만든 스레드(메인 스레드)에서 붙여야 한다.
    let _ = window.app_handle().run_on_main_thread(move || windows::attach_magnet(raw));
}

/// 다른 OS에서는 아직 자석 정렬을 하지 않는다.
#[cfg(not(windows))]
pub fn attach_magnet(_window: &WebviewWindow) {}
