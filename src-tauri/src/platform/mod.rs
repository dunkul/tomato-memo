//! OS별 코드. 다른 곳에서는 이 모듈의 함수만 부른다.

use crate::backup::LocalTime;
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

/// 앱을 시작하지 못했을 때 알린다. 배포 빌드는 콘솔이 없어서, 알리지 않으면 아무 말 없이 꺼진다.
#[cfg(windows)]
pub fn show_fatal_error(message: &str) {
    windows::show_error_box("토마토메모", message);
}

#[cfg(not(windows))]
pub fn show_fatal_error(message: &str) {
    eprintln!("{message}");
}

/// 이 컴퓨터 시간대의 시각. 알 수 없으면 협정 세계시를 쓴다.
pub fn local_time(unix_ms: i64) -> LocalTime {
    #[cfg(windows)]
    if let Some(local) = windows::local_time(unix_ms) {
        return local;
    }
    LocalTime::utc(unix_ms)
}
