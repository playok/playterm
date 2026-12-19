# 다음 릴리스 변경 내역

UNRELEASED — v0.8.8 이후 개발 변경을 여기에 기록합니다. v0.8.8에 포함한 사항은 [해당 버전 변경 내역](v0.8.8.md)을 확인하세요.

## Highlights

- SSH의 양자 내성 키 교환을 문서에 명시하고 범위를 넓혔습니다. 지금까지도 `mlkem768x25519-sha256`(X25519MLKEM768)을 가장 먼저 제안해 왔고, 이제 NIST 곡선 하이브리드 `mlkem768nistp256-sha256`, `mlkem1024nistp384-sha384`도 그 다음으로 제안합니다. 이 방식만 허용하는 서버에도 연결됩니다. 지원하지 않는 서버는 지금처럼 기존 키 교환으로 연결합니다.

## Fixes

- 아직 없습니다.

## Compatibility and update notes

- 아직 없습니다.

## Known limitations

- 기존 제한은 [v0.8.8 변경 내역](v0.8.8.md)을 확인하세요.
