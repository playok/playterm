# 의존성 검사와 예외

PR과 master push의 `Dependency policy` 워크플로는 cargo-deny 0.22.3으로 모든 기능을 켠 워크스페이스의 라이선스와 RustSec 권고를 검사한다. 루트와 독립된 `fuzz/`의 두 lockfile을 같은 정책으로 각각 검사하며, 루트 검사가 실패해도 fuzz 검사를 실행한다.

```sh
python3 scripts/check-license-exceptions.py
python3 scripts/test-license-exceptions.py
cargo deny --all-features check --warn unmaintained licenses advisories
cargo deny --manifest-path fuzz/Cargo.toml --config deny.toml --all-features check --warn unmaintained licenses advisories
```

`deny.toml`의 허용 목록에 없는 라이선스, 알려진 취약점·unsound 권고, yanked 버전은 실패한다. 유지보수 종료 공지는 취약점과 구분해 경고로 표시하며 숨기지 않는다. 취약점 ignore는 비어 있다. 예외가 필요해도 포괄적 allow로 검사를 우회하지 말고, 영향 범위와 기한을 검토한 뒤 이유와 함께 남긴다.

## 라이선스

MPL-2.0은 전역으로 허용하지 않는다. `serialport`와 `option-ext`만 크레이트별 예외이며, [정책 파일](../policy/license-exceptions.toml)에 사용 이유와 원본 소스를 기록한다. 예외를 추가하거나 바꿀 때는 cargo-deny 목록과 정책 파일이 정확히 일치해야 한다. 이유가 없거나 임시 문구이면 CI가 실패한다.

라이브러리의 원본 라이선스와 소스 링크는 앱의 도움말 → 오픈소스 라이선스에 빌드별로 포함한다. 배포자는 MPL 구성 요소의 원본 소스와 고지를 계속 제공하고, 해당 파일을 수정하면 수정한 소스도 MPL 조건에 맞게 제공해야 한다. [Mozilla의 배포 안내](https://www.mozilla.org/en-US/MPL/2.0/FAQ/)를 참고한다. 아이콘 폰트의 Apache-2.0 고지는 `assets/icons/LICENSE.txt`와 앱의 라이선스 목록에 유지한다.

허용 목록에 명시한 그 밖의 라이선스:

- OFL-1.1·Ubuntu-font-1.0: egui 기본 글꼴(`epaint_default_fonts`).
- CDLA-Permissive-2.0: `webpki-root-certs`의 Mozilla 루트 인증서 데이터. RDP 게이트웨이 TLS(`sspi`)가 사용한다.
- NCSA: 퍼징 도구 `libfuzzer-sys`가 포함한 LLVM libFuzzer. fuzz 실행 파일은 릴리스 패키지에 포함하지 않는다. 자체 fuzz 크레이트는 저장소와 같은 MIT다.

## 권고 현황 (2026-12-18)

- [RUSTSEC-2023-0071](https://rustsec.org/advisories/RUSTSEC-2023-0071.html)(`rsa`)은 `rsa 0.10.0`부터 패치 버전으로 등록됐다. russh 0.66, ironrdp-connector 0.13(sspi 0.24, picky 7)으로 올려 `rsa 0.10.0-rc.18`을 없앴다. 그에 따라 v0.7.0부터 두었던 [로컬 RSA 파일 서명 차단](security-rsa-223.md)도 풀었다(#223).
- `p521 0.14.0`의 RUSTSEC-2026-0662는 0.14.1로, yanked `serde 1.0.229`·`ecdsa 0.17.0`·`owned_ttf_parser 0.25.1`·`pin-project-lite 0.2.17`은 최신 패치로 갱신했다.
- `heapless 0.7.17`(winscard → iso7816 경로)의 unsound 권고는 워크스페이스가 직접 쓰지 않는 의존성이라 cargo-deny 기본값(`unsound = "workspace"`)으로는 실패하지 않는다. `cargo audit`에서는 경고로 보인다.
- 유지보수 종료 경고: `chrono`, `ttf-parser`, `pin-utils`, `atomic-polyfill`, 일부 zbus 의존성.

## 업데이트

Dependabot은 루트와 `/fuzz`의 Cargo 및 GitHub Actions 업데이트를 매주 월요일 09:00 KST에 확인한다. 호환 가능한 Cargo minor/patch 업데이트는 묶고 major 업데이트는 따로 검토한다. Actions는 40자리 커밋 SHA로 고정하고 주석에 태그를 적으며, Dependabot이 고정 SHA의 갱신 PR을 연다. SHA를 갱신할 때는 해당 저장소의 태그가 가리키는 실제 커밋을 확인한다. 이 검사는 코드 서명·공증이나 실장비 호환성 검사를 대체하지 않는다.
