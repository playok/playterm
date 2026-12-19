# 다음 릴리스 변경 내역

UNRELEASED — v0.8.8 이후 개발 변경을 여기에 기록합니다. v0.8.8에 포함한 사항은 [해당 버전 변경 내역](v0.8.8.md)을 확인하세요.

## Highlights

- SSH의 양자 내성 키 교환을 문서에 명시하고 범위를 넓혔습니다. 지금까지도 `mlkem768x25519-sha256`(X25519MLKEM768)을 가장 먼저 제안해 왔고, 이제 NIST 곡선 하이브리드 `mlkem768nistp256-sha256`, `mlkem1024nistp384-sha384`도 그 다음으로 제안합니다. 이 방식만 허용하는 서버에도 연결됩니다. 지원하지 않는 서버는 지금처럼 기존 키 교환으로 연결합니다.

## Fixes

- RSA 개인 키 파일(`id_rsa` 등)로 다시 로그인할 수 있습니다. v0.7.0부터 RUSTSEC-2023-0071 임시 완화로 RSA 파일 키의 서명을 막아 비밀번호를 물었는데, v0.8.8에서 이 권고가 패치된 `rsa 0.10.0`으로 올렸으므로 차단을 풀었습니다. RSA 키에 맞춘 OpenSSH 사용자 인증서도 씁니다. [#223](https://github.com/playok/playterm/issues/223)

## Compatibility and update notes

- 기본 키 목록에 `~/.ssh/id_rsa`가 있으면 이제 그 키도 서버에 제시합니다. 서버가 그 키를 받으면 비밀번호를 묻지 않고 로그인합니다.

## Known limitations

- 기존 제한은 [v0.8.8 변경 내역](v0.8.8.md)을 확인하세요.
