# 다음 릴리스 변경 내역

UNRELEASED — v0.8.7 이후 개발 변경을 여기에 기록합니다. v0.8.7에 포함한 사항은 [해당 버전 변경 내역](v0.8.7.md)을 확인하세요.

## Highlights

- SSH 호스트 키를 확인할 때 OpenSSH의 `~/.ssh/known_hosts`와 시스템 `ssh_known_hosts`도 읽기 전용으로 함께 확인합니다. OpenSSH로 이미 신뢰한 서버는 '알 수 없는 호스트' 확인 창을 다시 띄우지 않습니다. 그 파일에 다른 키가 기록되어 있으면 키 변경으로 보고 접속을 거부하며, 기록된 파일과 줄을 알려 줍니다. 그 파일의 `@cert-authority`·`@revoked`도 반영합니다. Windows에서는 다른 계정이 만들거나 고칠 수 있는 파일(예: OpenSSH 서버가 없어 `%ProgramData%\ssh`가 없는 PC)은 건너뜁니다. 새로 신뢰한 키는 지금처럼 앱 `known_hosts`에만 기록합니다. 도구 → 저장된 호스트 키·인증서에서 OpenSSH 항목을 읽기 전용으로 볼 수 있습니다. [#299](https://github.com/playok/playterm/issues/299)

- rlogin이 창 크기 협상(RFC 1282)을 지원합니다. 서버가 긴급 데이터로 창 크기를 요청하면 현재 크기를 보내고, 이후 터미널 크기를 바꿀 때마다 다시 보냅니다. 직접 접속할 때는 예약된 소스 포트(512–1023)에서 접속을 시도해 `.rhosts`/`hosts.equiv` 신뢰 인증을 쓰는 `rlogind`에도 로그인할 수 있습니다. 예약 포트를 쓸 수 없으면 임의 포트로 접속합니다. 서버가 로그인을 거부하면 서버가 보낸 사유를 보여 주고, 예약 포트를 쓰지 못한 경우에는 그것이 원인일 수 있다고 알려 줍니다. [#300](https://github.com/playok/playterm/issues/300)

- 의존성 정책을 CI에 넣었습니다. PR과 master push마다 cargo-deny로 라이선스와 RustSec 권고를 검사하고, MPL-2.0은 이유를 남긴 크레이트별 예외로만 허용합니다. Dependabot이 Cargo와 GitHub Actions 업데이트를 매주 열고, 워크플로의 Actions는 커밋 SHA로 고정했습니다. [#207](https://github.com/playok/playterm/issues/207)
- SSH 라이브러리(russh 0.66)와 RDP 라이브러리(ironrdp-connector 0.13)를 올려 RSA 타이밍 공격 권고(RUSTSEC-2023-0071)가 패치된 `rsa 0.10.0`을 씁니다. `p521` 권고(RUSTSEC-2026-0662)와 yanked 의존성도 함께 갱신했습니다. OpenSSH 사용자 인증서로 RSA 키 인증을 할 때도 일반 RSA 키처럼 서버가 지원하는 `rsa-sha2-512`/`rsa-sha2-256`으로 서명합니다.

- 사이트별 붙여넣기 지연을 추가했습니다. 사이트 편집 → '붙여넣기 지연'에서 줄마다·바이트마다 기다릴 시간(ms)을 정하면, 붙여넣은 내용을 UI가 아니라 연결 태스크에서 그 간격으로 나눠 보냅니다. 긴 설정을 한꺼번에 받으면 입력을 잃는 스위치·라우터 콘솔과 느린 보드용입니다. 보내는 동안 입력한 글자는 바로 전달되고, Ctrl+C를 누르면 남은 붙여넣기를 버립니다. SSH·Telnet·rlogin·Raw·시리얼에 적용되며 RDP에는 적용하지 않습니다. 기본값은 0(꺼짐)이고, 설정하지 않은 사이트는 `sessions.toml`에 새 항목이 생기지 않습니다. [#249](https://github.com/playok/playterm/issues/249)

- 시리얼 고급 설정을 추가했습니다. 사이트 편집에서 포트를 열 때의 DTR/RTS 신호(기본: 켬), BREAK 길이(50–5000 ms, 기본 300 ms), 로컬 에코를 정할 수 있습니다. 연결 중에는 도구 메뉴와 탭 메뉴에서 DTR과 RTS를 켜고 끌 수 있습니다. 하드웨어 흐름 제어(RTS/CTS)를 쓰면 RTS는 드라이버가 제어하므로 설정할 수 없습니다. 신호를 지원하지 않는 USB 어댑터에서는 오류를 알리고 연결은 유지합니다. 로컬 에코는 입력한 글자, Enter(줄바꿈), Backspace만 표시하고 방향키 같은 제어 키는 표시하지 않습니다. 기본값을 쓰는 사이트는 `sessions.toml`이 바뀌지 않습니다. [#249](https://github.com/playok/playterm/issues/249)

## Fixes

- 시리얼 세션에서 BREAK를 지원하지 않는 USB 어댑터나 드라이버로 'BREAK 신호 보내기'를 누르면 연결이 끊기던 문제를 고쳤습니다. 이제 사유를 알리고 연결은 유지합니다. BREAK 상태를 해제하지 못하면 한 번 더 시도하고, 그래도 실패하면 회선으로 데이터를 보낼 수 없으므로 그 이유와 함께 연결을 끝냅니다. [#313](https://github.com/playok/playterm/issues/313)

## Compatibility and update notes

- 아직 없습니다.

## Known limitations

- 시리얼 Mark/Space 패리티는 쓰는 시리얼 라이브러리(`serialport`)가 지원하지 않아 제공하지 않습니다.
- 기존 제한은 [v0.8.7 변경 내역](v0.8.7.md)을 확인하세요.
- rlogin 예약 소스 포트는 Linux에서 root 권한(또는 `CAP_NET_BIND_SERVICE`)이 있어야 쓸 수 있습니다. 프록시를 거치면 프록시가 연결을 대신 열기 때문에 예약 포트를 쓸 수 없고, 프록시가 긴급 데이터를 전달하지 않으면 창 크기도 협상되지 않습니다. 출력 비우기(0x02)와 흐름 제어(0x10/0x20) 긴급 데이터는 무시합니다.
