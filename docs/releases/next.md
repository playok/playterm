# 다음 릴리스 변경 내역

UNRELEASED — v0.8.4 이후 개발 변경을 여기에 기록합니다. v0.8.4에 포함한 사항은 [해당 버전 변경 내역](v0.8.4.md)을 확인하세요.

## Highlights

- 탭 바의 마지막 탭 우측에 `+` 버튼을 추가해 도구 모음이나 단축키 없이도 해당 탭 그룹에 바로 새 탭을 열 수 있습니다(#284).

## Fixes

- SSH 등 원격 세션에서 Claude Code 같은 TUI 프로그램이 확장 키보드 프로토콜(Kitty keyboard protocol / xterm `modifyOtherKeys`)을 활성화했을 때 `Shift+Enter`, `Ctrl+Enter`, `Alt+Enter` 줄바꿈 입력이 일반 `Enter`로 전송되던 문제를 수정했습니다(#282).

## Compatibility and update notes

- 아직 없습니다.

## Known limitations

- 기존 제한은 [v0.8.4 변경 내역](v0.8.4.md)을 확인하세요.
