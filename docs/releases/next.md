# 다음 릴리스 변경 내역

UNRELEASED — v0.8.7 이후 개발 변경을 여기에 기록합니다. v0.8.7에 포함한 사항은 [해당 버전 변경 내역](v0.8.7.md)을 확인하세요.

## Highlights

- SSH 호스트 키를 확인할 때 OpenSSH의 `~/.ssh/known_hosts`와 시스템 `ssh_known_hosts`도 읽기 전용으로 함께 확인합니다. OpenSSH로 이미 신뢰한 서버는 '알 수 없는 호스트' 확인 창을 다시 띄우지 않습니다. 그 파일에 다른 키가 기록되어 있으면 키 변경으로 보고 접속을 거부하며, 기록된 파일과 줄을 알려 줍니다. 그 파일의 `@cert-authority`·`@revoked`도 반영합니다. Windows에서는 다른 계정이 만들거나 고칠 수 있는 파일(예: OpenSSH 서버가 없어 `%ProgramData%\ssh`가 없는 PC)은 건너뜁니다. 새로 신뢰한 키는 지금처럼 앱 `known_hosts`에만 기록합니다. 도구 → 저장된 호스트 키·인증서에서 OpenSSH 항목을 읽기 전용으로 볼 수 있습니다. [#299](https://github.com/playok/playterm/issues/299)

## Fixes

- 아직 없습니다.

## Compatibility and update notes

- 아직 없습니다.

## Known limitations

- 기존 제한은 [v0.8.7 변경 내역](v0.8.7.md)을 확인하세요.
