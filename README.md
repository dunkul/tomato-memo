# 토마토메모

Windows 10, 11 (64비트) 바탕화면에 붙여 두는 메모 앱입니다. 광고, 회원가입, 사용 통계가 없고 인터넷에 연결하지 않습니다.

쓰던 메모 앱에 광고와 제휴 프로그램 설치가 딸려 와서 제가 쓰려고 만들었습니다. 필요한 분은 받아 쓰셔도 됩니다. 질문이나 요청에 답하는 것은 약속하지 못합니다.

![바탕화면에 띄운 메모 4장](docs/images/sticky-notes.png)

## 할 수 있는 것

- 바탕화면에 포스트잇처럼 메모를 띄웁니다. 색 6가지, 항상 위, 제목만 남기고 접기, 메모끼리 붙는 자석 정렬이 있습니다.
- 포스트잇 대신 한 창에서 탭으로 모든 메모를 볼 수도 있습니다.
- `- [ ] `를 치면 체크 상자, `- `는 점 목록, `# `는 제목이 됩니다. 메모는 쓴 글자 그대로 저장됩니다.
- 입력을 멈추고 0.5초 뒤에 자동 저장합니다. 저장 단추는 없습니다.
- 목록 창에서 제목과 내용을 검색합니다.
- 지운 메모는 휴지통에 30일 동안 남습니다.
- 하루 한 번 자동으로 백업하고 최근 14개를 남깁니다. 설정에서 백업한 때로 되돌릴 수 있습니다.
- 모든 메모를 txt 파일로 내보냅니다.

![한 창에서 탭으로 모든 메모를 보는 탭 창](docs/images/tabs.png)

<p>
  <img src="docs/images/list.png" alt="메모 목록과 검색" width="49%">
  <img src="docs/images/settings.png" alt="설정: 자동 실행, 내보내기, 백업과 복원" width="49%">
</p>

## 설치

1. [Releases](../../releases)에서 `tomato-memo_버전_x64-setup.exe`를 받습니다.
2. 받은 파일을 실행합니다. 관리자 권한 없이 현재 사용자에게 설치됩니다.

### "Windows의 PC 보호" 경고가 뜰 때

설치 파일에 코드 서명을 하지 않아서 Windows SmartScreen이 경고를 띄웁니다. **추가 정보**를 누른 뒤 **실행**을 누르면 설치가 계속됩니다.

받은 파일이 릴리스의 파일과 같은지 보려면 PowerShell에서 아래 명령을 실행합니다. 나온 값을 릴리스 페이지의 파일 옆에 적힌 SHA-256 값과 비교합니다.

```powershell
Get-FileHash .\tomato-memo_0.1.0_x64-setup.exe -Algorithm SHA256
```

## 메모가 저장되는 곳

```
%APPDATA%\kr.xingxing.memo\tomato-memo.db       메모
%APPDATA%\kr.xingxing.memo\backups\             자동 백업
```

설정 화면의 "백업 폴더 열기"로 바로 열 수 있습니다. 메모 파일을 옮기거나 따로 보관하려면 앱을 트레이의 "종료"로 끈 뒤 복사합니다.

## 제거

Windows 설정의 앱 목록에서 토마토메모를 제거합니다. 제거해도 메모와 백업은 남아서, 다시 설치하면 그대로 이어서 쓸 수 있습니다.

제거 화면에서 **메모와 백업까지 모두 지우기**를 고르면 위 폴더가 통째로 지워지고 되돌릴 수 없습니다.

## 네트워크

앱은 인터넷에 연결하지 않습니다. 업데이트 확인도 하지 않으니 새 버전은 Releases에서 직접 받아야 합니다.

설치 프로그램은 화면을 그리는 Microsoft WebView2가 PC에 없을 때만 Microsoft에서 받아 설치합니다. Windows 10, 11에는 보통 이미 들어 있습니다.

## 직접 빌드하기

Node.js와 Rust가 필요합니다.

```
npm install
npm run app:dev      # 개발 실행. 개발용 데이터 폴더(kr.xingxing.memo.dev)를 따로 씁니다
npm run app:build    # 설치 파일 만들기
npm test             # Rust 테스트
npm run test:web     # 화면 쪽 테스트
```

기획과 동작 규칙은 [docs/PLAN.md](docs/PLAN.md)에, 작업 규칙은 [CLAUDE.md](CLAUDE.md)에 있습니다.

## 만든 방법

이 프로그램은 Claude Code(Claude Opus 5.6)로 바이브 코딩해서 만들었습니다.

## 라이선스

[MIT](LICENSE)
