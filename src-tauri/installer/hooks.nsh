; 토마토메모 설치 프로그램에 끼우는 NSIS 매크로. tauri.conf.json의 bundle.windows.nsis.installerHooks.

; 제거할 때 "Windows를 켤 때 시작" 값을 지운다.
; 앱은 이 값을 앱 식별자(BUNDLEID) 이름으로 쓰는데, Tauri 기본 제거 프로그램은 제품 이름으로만 지운다.
; 업데이트로 다시 설치하는 중(/UPDATE)이면 설정을 지키려고 남긴다.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${BUNDLEID}"
  ${EndIf}
!macroend
