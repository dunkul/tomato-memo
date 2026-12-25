//! OS별 코드. 다른 곳에서는 이 모듈의 함수만 부른다.

use crate::backup::LocalTime;
use std::path::Path;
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

/// 탐색기로 폴더를 연다.
#[cfg(windows)]
pub fn open_folder(path: &Path) -> std::io::Result<()> {
    std::process::Command::new("explorer").arg(path).spawn().map(|_| ())
}

#[cfg(not(windows))]
pub fn open_folder(_path: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// 자동 실행에 등록할 명령줄. 지금 실행 중인 프로그램이다.
fn autostart_command() -> std::io::Result<String> {
    Ok(format!("\"{}\"", std::env::current_exe()?.display()))
}

/// Windows에 로그인할 때 자동으로 실행하도록 등록되어 있는지. `name`은 앱마다 다른 등록 이름이다.
#[cfg(windows)]
pub fn autostart_enabled(name: &str) -> bool {
    windows::read_run_value(windows::RUN_KEY, name).is_some()
}

#[cfg(not(windows))]
pub fn autostart_enabled(_name: &str) -> bool {
    false
}

/// 로그인할 때 자동 실행을 켜거나 끈다. 켤 때는 지금 실행 중인 프로그램을 등록한다.
#[cfg(windows)]
pub fn set_autostart(name: &str, enabled: bool) -> std::io::Result<()> {
    if enabled {
        windows::write_run_value(windows::RUN_KEY, name, &autostart_command()?)
    } else {
        windows::delete_run_value(windows::RUN_KEY, name)
    }
}

#[cfg(not(windows))]
pub fn set_autostart(_name: &str, _enabled: bool) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// 자동 실행이 켜져 있는데 등록된 경로가 지금 프로그램과 다르면 고친다. 설치 위치가 바뀐 경우다.
#[cfg(windows)]
pub fn refresh_autostart(name: &str) {
    let (Some(registered), Ok(current)) = (windows::read_run_value(windows::RUN_KEY, name), autostart_command())
    else {
        return;
    };
    if !registered.eq_ignore_ascii_case(&current) {
        if let Err(e) = windows::write_run_value(windows::RUN_KEY, name, &current) {
            eprintln!("자동 실행 경로를 고치지 못했습니다: {e}");
        }
    }
}

#[cfg(not(windows))]
pub fn refresh_autostart(_name: &str) {}
