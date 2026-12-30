# playterm

**한국어** | [English](README.en.md) | [日本語](README.ja.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | [Português (Brasil)](README.pt-BR.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [繁體中文](README.zh-TW.md) | [Русский](README.ru.md)

[보안 취약점 비공개 보고](SECURITY.md)

[기여 안내](CONTRIBUTING.md) | [버전별 변경 내역](docs/releases/)

이 README는 개발 중인 master 기준입니다. [v0.9.2 변경 내역](docs/releases/v0.9.2.md)과
[릴리스별 설명](https://github.com/playok/playterm/releases)에서 배포 버전의 기능과 주의사항을 확인하세요.

**관리하는 모든 장비를 한 창에서 — SSH, Telnet, 시리얼 콘솔, Windows 원격 데스크톱을 탭으로.**

playterm은 Rust(egui + alacritty_terminal + russh + IronRDP)로 만든 Windows·macOS·Linux 터미널입니다.
x64·ARM64용 실행 파일 하나로 동작하며, 설치나 런타임 설치가 필요 없습니다(Linux는 [아래 시스템 라이브러리](#linux)가 필요합니다).

![SSH에 접속한 playterm (다크 테마)](docs/screenshots/main-dark.png)

## 주요 기능

- **SSH · Telnet · 시리얼 · RDP** 를 한 창에서 함께 사용
- **화면 분할**: 탭을 가장자리로 끌어 여러 세션을 동시에 보기
- **여러 사이트 한 번에 연결**: Ctrl/Shift+클릭으로 골라 한꺼번에 열거나, **템플릿**(탭·좌우·위아래·격자)으로 저장해 더블클릭으로 열기
- **SSH**: 키 인증(OpenSSH / PuTTY `.ppk`, Pageant, Windows OpenSSH 에이전트), `-L` / `-R` / `-D` 포트 포워딩, 터미널 옆 SFTP 탐색기
- **원격 데스크톱**: 탭 크기에 맞춘 해상도 자동 조절, 소리 재생, 한글 IME 입력, 서버 인증서 고정. 클립보드·폴더·프린터 공유는 Windows 전용
- **비밀번호 볼트**: 저장한 비밀번호를 OS 키체인(macOS 키체인 · Windows 자격 증명 관리자 · Linux Secret Service)에 둔 키로 암호화 (XChaCha20-Poly1305). 접속할 때 마스터 비밀번호를 묻지 않습니다
- **사이트 목록 내보내기/가져오기**: 사이트와 저장된 비밀번호를 파일 하나로 내보내고 다른 PC 에서 가져옵니다. 이때만 마스터 비밀번호로 암호화합니다 (Argon2id + XChaCha20-Poly1305)
- **도구 모음 주소칸**: `user@host`, `ssh://…`, `telnet://…` 는 바로 연결하고, 사용자 없는 호스트는 채워진 빠른 연결 창을 엽니다
- **네트워크 장비 작업에 편리**: 자동 로그인, 여러 탭 동시 입력, 세션 로그, 접속 유지, CP949(EUC-KR) 및 인코딩 자동 감지, ZMODEM 받기·보내기(`sz`/`rz`)
- **사이트 관리**: 폴더, 사이트별 탭 색상, PuTTY·Xshell·SecureCRT 세션 가져오기, 연결 전 탭의 `playterm>` 명령 프롬프트
- 한국어 / English / 日本語 / 简体中文 / Español / Português (Brasil) / Deutsch / Français / 繁體中文 / Русский UI, 다크 / 라이트 테마

## 화면

| 템플릿으로 두 서버를 좌우로 열기 | 연결 전 탭의 시작 화면 |
| --- | --- |
| ![템플릿으로 두 SSH 세션을 좌우로 연 화면 (라이트 테마)](docs/screenshots/split-light.png) | ![최근 연결과 빠른 연결 버튼이 있는 시작 화면 (라이트 테마)](docs/screenshots/start-light.png) |

## 구조

| 크레이트 | 역할 |
|---|---|
| `crates/playterm-term` | 터미널 에뮬레이션(alacritty_terminal), 다국어 문자셋 변환, 색상 팔레트 |
| `crates/playterm-net` | SSH(russh) / Telnet / 시리얼 / RDP(IronRDP) 전송, 세션 이벤트·명령 채널, ZMODEM 받기·보내기 |
| `crates/playterm-types` | 설정·전송이 공유하는 프로토콜·포워딩·시리얼·RDP 설정 타입 |
| `crates/playterm-config` | 세션 목록(`sessions.toml`), 비밀번호 볼트(`vault.toml`), 설정(`settings.toml`) |
| `crates/playterm-i18n` | 10개 언어 UI 문구·번역 검증 |
| `crates/playterm` | GUI 앱(eframe/egui): 렌더링, 키보드/IME 입력, 대화상자, 업데이트 |
| `crates/playterm-sign` | 릴리스 체크섬 서명 도구 (릴리스 빌드용) |

## 빌드

```powershell
cargo build --release
```

- Rust 1.95+ 와 MSVC 빌드 도구(Visual Studio 2022)가 필요합니다.
- **Windows ARM64에서는 clang도 필요합니다** (암호 라이브러리 `ring` 빌드용):
  `winget install LLVM.LLVM` 후 `C:\Program Files\LLVM\bin` 을 PATH에 추가.

### Windows 개발 환경 설치 (새 PC)

PowerShell 에서 한 번만 실행합니다. Build Tools 는 C++ 도구를 ARM64·x64 둘 다 넣어야 `release.cmd` 가 두 아키텍처를 모두 빌드합니다.

```powershell
winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.VC.Tools.ARM64 --add Microsoft.VisualStudio.Component.Windows11SDK.26100 --includeRecommended"
winget install LLVM.LLVM
winget install Rustlang.Rustup              # ARM64 PC 에서는 --architecture arm64 를 붙이세요 (아래 참고)
# 새 터미널을 연 뒤
rustup default stable
rustup component add clippy rustfmt
rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc
```

**Windows ARM64 (Snapdragon 등) 에서 겪은 점**

- **Git Bash 는 x64 에뮬레이션으로 돕니다.** 그 안에서는 `$PROCESSOR_ARCHITECTURE` 가 `AMD64` 로 나와 x64 PC 처럼 보입니다.
  아키텍처는 PowerShell 에서 `[System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture` 로 확인하세요(`Arm64`).
- rustup 은 **ARM64 판**을 설치해야 합니다(`winget install Rustlang.Rustup --architecture arm64`). x64 판을 깔면 컴파일러가 에뮬레이션으로 돌아 느리고,
  기본 타깃도 x64 가 됩니다. 설치 뒤 `rustc -vV` 의 `host:` 가 `aarch64-pc-windows-msvc` 인지 확인합니다.
- winget 은 ARM64 PC 에 LLVM ARM64 판(`woa64`)을 설치합니다. 그대로 쓰면 되고, 이 clang 으로 x64 교차 빌드(`--target x86_64-pc-windows-msvc`)도 됩니다.
- Build Tools 의 `VCTools` 워크로드만으로는 대상 아키텍처 도구가 빠질 수 있으니 `VC.Tools.ARM64`·`VC.Tools.x86.x64` 를 명시합니다.
- 설치가 바꾼 PATH(`%USERPROFILE%\.cargo\bin`, LLVM)는 **새로 연 터미널부터** 적용됩니다. `build.cmd`·`release.cmd` 는 LLVM 경로를 스스로 넣지만,
  `cargo build` 를 직접 쓸 때는 LLVM 이 PATH 에 있어야 합니다.
- PowerShell 에서는 현재 폴더의 스크립트를 `.\build.cmd` 처럼 경로를 붙여 실행합니다.
- ARM64 PC 에서 만든 x64 exe 는 실행해도 ARM64 의 x64 에뮬레이션 위에서 도는 것이므로, 네이티브 x64 시험을 대신하지 않습니다.
- 참고 시간(Snapdragon X2 Elite, 처음 빌드): ARM64 릴리스 약 3분, x64 교차 릴리스 약 2분 30초.

### 스크립트 (cmd)

| 명령 | 하는 일 |
|---|---|
| `build.cmd` | 릴리스 빌드 → `target\release\playterm.exe` (`build.cmd debug` 는 디버그 빌드) |
| `release.cmd` | clippy 검사 → 테스트 → ARM64·x64 패키지 → `dist\` 에 zip 과 `SHA256SUMS.txt` (`release.cmd x64` 처럼 하나만도 가능) |

두 스크립트 모두 LLVM(clang) 경로를 알아서 PATH 에 넣고, `--locked` 로 빌드해 `Cargo.lock` 에 적힌 의존성 버전만 씁니다.
`release.cmd` 는 커밋하지 않은 변경이 있으면 멈춥니다(시험용 패키지는 `release.cmd dirty`).

### GitHub 릴리스 (자동 빌드)

`v` 로 시작하는 태그를 푸시하면 GitHub Actions(`.github/workflows/release.yml`)가 Windows 에서 clippy 검사 → 테스트 → x64·ARM64 패키지를,
macOS 에서 테스트 → arm64·x64 `playterm.app` DMG·zip(ad-hoc 서명)을 만들고, 둘 다 성공하면 그 태그의 릴리스에 DMG 두 개, zip 네 개와 `SHA256SUMS.txt`,
그 서명 `SHA256SUMS.txt.sig`, macOS DMG·zip 의 `SHA256SUMS-macos.txt` 를 올립니다. 태그는 `Cargo.toml` 의 버전과 같아야 합니다.

코드 서명은 저장소 시크릿이 있을 때만 합니다(없으면 지금처럼 서명 없이 / ad-hoc). 릴리스 설명도 그에 맞춰 바뀝니다.
- Windows: `WINDOWS_CERT_PFX`(.pfx 의 base64), `WINDOWS_CERT_PASSWORD` → `signtool` 로 서명(SHA-256, 타임스탬프). 직접 할 때는 `package.ps1 -CodeSign`.
- macOS: `MACOS_CERT_P12`(Developer ID Application .p12 의 base64), `MACOS_CERT_PASSWORD` → hardened runtime 서명,
  `MACOS_NOTARY_APPLE_ID`·`MACOS_NOTARY_TEAM_ID`·`MACOS_NOTARY_PASSWORD` 까지 있으면 공증. 인증서는 작업 전용 키체인에 넣고 끝나면 지웁니다.

앱 안의 업데이트는 서명이 맞는 릴리스만 설치하므로, 저장소 시크릿 `PLAYTERM_SIGNING_KEY` 에 서명 개인 키(hex)가 있어야 태그 빌드가 성공합니다.
키는 `cargo run -p playterm-sign -- keygen > 키파일` 로 만들고(공개 키는 화면에 출력 → `crates/playterm/src/update.rs` 의 `PUBLIC_KEY`),
`gh secret set PLAYTERM_SIGNING_KEY < 키파일` 로 등록합니다. 개인 키는 저장소 밖에 안전하게 보관하세요. 잃어버리면 새 키를 만들고
`PUBLIC_KEY` 를 바꾼 버전을 낸 뒤, 그 전 버전 사용자는 한 번 직접 받아야 합니다.

```powershell
git tag v0.1.0
git push origin v0.1.0
```

Actions 탭에서 **Release → Run workflow** 로 직접 실행하면 릴리스는 만들지 않고, 같은 빌드 결과를 워크플로 아티팩트(`playterm-windows`, `playterm-macos`)로 남깁니다(빌드 시험용).

### 릴리스 패키지

```powershell
rustup target add x86_64-pc-windows-msvc     # 최초 1회
release.cmd                                  # 또는: pwsh scripts\package.ps1 (검사·테스트 없이 패키지만)
```

- `playterm-<버전>-windows-<아키텍처>.zip` 의 exe 는 **압축하지 않습니다(UPX 미사용)**. UPX 같은 실행 파일 압축은 백신이 오탐·차단하는 일이 잦아
  더 이상 `-upx.zip` 패키지를 만들지 않습니다. 예전 UPX 판 사용자도 앱 안 업데이트로 미압축 기본 패키지를 받습니다.
- C 런타임을 정적으로 링크하므로(`.cargo/config.toml`) VC++ 재배포 패키지 없이 실행됩니다.
- DLL 은 System32 에서만 불러옵니다(`/DEPENDENTLOADFLAG` 링크 옵션과 시작 시 `SetDefaultDllDirectories`). exe 와 같은 폴더(예: 다운로드 폴더)에
  같은 이름의 DLL 이 있어도 쓰이지 않습니다.
- 화면은 OpenGL(glow)로 그리고, OpenGL 을 쓸 수 없는 환경(GPU 없는 VM 등)에서는 자동으로 wgpu(DX12)로 전환합니다.
  환경변수 `PLAYTERM_RENDERER=wgpu` 또는 `glow` 로 강제할 수 있습니다.
- 아이콘은 `assets/make_icon.py` 로 생성합니다 (`playterm.png`, `playterm.ico`, macOS 용 `playterm.icns`).
- 버튼 아이콘은 Material Symbols Rounded(Apache-2.0)에서 쓰는 아이콘만 잘라 낸 글꼴(`assets/icons/material-symbols-subset.ttf`, 약 7 KB)로 그립니다.
  `crates/playterm/src/icon.rs` 에 아이콘을 추가하면 `python assets/make_icon_font.py`(fontTools 필요)로 다시 만드세요. 빠진 아이콘은 테스트가 알려 줍니다.

### macOS (.app)

macOS 에서도 빌드해 실행할 수 있습니다(Rust 1.95+ 와 Xcode 명령줄 도구 필요, macOS 11 이상에서 실행).

```sh
cargo build --release                        # target/release/playterm
scripts/package-macos.sh                     # arm64·x64 → dist/playterm-<버전>-macos-<arch>.dmg·.zip (playterm.app)
scripts/package-macos.sh universal           # Apple silicon·Intel 겸용 앱 하나 (lipo)
RUSTUP_TOOLCHAIN=1.95 scripts/package-macos.sh arm64   # 기본이 아닌 툴체인으로
```

- DMG 를 열어 `playterm.app` 을 Applications 링크로 끌어 놓으면 됩니다(또는 zip 을 풀어 응용 프로그램 폴더로 옮겨도 됩니다). DMG·zip 의
  SHA-256 은 `dist/SHA256SUMS-macos.txt` 에 씁니다. Developer ID 가 있으면 DMG 도 서명하고, 공증 secret 이 있으면 공증·staple 합니다.
- 기본은 **ad-hoc 서명**입니다. 인터넷에서 받은 앱은 처음 실행할 때 Gatekeeper 가 막으므로 우클릭 → 열기(또는 시스템 설정 → 개인정보 보호 및 보안 →
  그래도 열기)로 엽니다. 환경변수 `MACOS_SIGN_IDENTITY` 에 "Developer ID Application" 인증서 이름을 주면 hardened runtime 과 타임스탬프로
  서명합니다. `MACOS_NOTARY_APPLE_ID`·`MACOS_NOTARY_TEAM_ID`·`MACOS_NOTARY_PASSWORD`(앱 암호)까지 주면 공증(`notarytool submit --wait`)하고
  티켓을 붙인(`stapler staple`) 뒤 Gatekeeper 판정을 확인하고 zip 을 다시 만듭니다.
- 터미널 기본 글꼴은 Menlo, 한글은 Apple SD Gothic Neo 로 그립니다. SSH 기본 사용자는 `USER`, 에이전트는 `SSH_AUTH_SOCK` 을 씁니다.
- 앱 안의 자동 설치는 Windows 에서만 됩니다. macOS 에서는 새 버전(그 릴리스에 이 Mac 용 zip 이 있을 때)을 알려 주고 릴리스 페이지를 엽니다.

### Linux

릴리스의 `playterm-<버전>-linux-<arch>.tar.gz`(x64 / arm64)를 풀고 `playterm` 을 실행합니다. glibc 2.35 이상(Ubuntu 22.04, Debian 12, Fedora 36 이후)이
필요하고, X11 또는 Wayland(OpenGL), ALSA, libudev, OpenSSL 3, 그리고 키보드 처리에 쓰는 `libxkbcommon-x11`·`libxcb-xkb` 가 필요합니다.
이 두 라이브러리는 실행 중에 불러오므로(`dlopen`) `ldd` 결과에는 나타나지 않습니다. 데스크톱이 없는 최소 설치나 VM 에서는 빠져 있을 수 있습니다.

Ubuntu/Debian 에서 `libxkbcommon-x11.so could not be loaded` 오류로 종료되면:

```sh
sudo apt install libxkbcommon-x11-0 libxcb-xkb1
```

- Linux 에서는 앱 안 업데이트(새 버전 알림 포함)를 제공하지 않으니 새 버전은 릴리스 페이지에서 직접 받으세요.
  무결성은 `SHA256SUMS-linux.txt` 로 확인합니다(`sha256sum -c --ignore-missing SHA256SUMS-linux.txt`).
- 직접 패키지를 만들려면 Linux 에서 `scripts/package-linux.sh` 를 실행합니다(빌드 의존성은 [CONTRIBUTING.md](CONTRIBUTING.md)).
  그 기계의 아키텍처용 `dist/playterm-<버전>-linux-<arch>.tar.gz` 와 `dist/SHA256SUMS-linux-<arch>.txt` 를 만듭니다.

## 실행

실제 서버·장비의 [호환성 검증](docs/compatibility.md), [부하 시험](docs/stress-testing.md), [릴리스 절차](docs/release-process.md), [실행 결과](docs/validation.md)를 참고하세요.

```powershell
playterm                                  # 연결 대화상자
playterm ssh://user@host:22               # 바로 접속
playterm --cp949 telnet://192.168.0.1     # CP949(EUC-KR) 구형 장비
playterm -i ~/.ssh/id_ed25519 ssh://user@host   # 키 파일 지정
playterm -L 8080:db:5432 -D 1080 ssh://user@host   # 포트 포워딩 (OpenSSH 와 같은 형식, -R 도 지원)
playterm serial://COM3:115200             # 시리얼 콘솔 (8N1)
playterm rdp://user@host                  # Windows 원격 데스크톱
```

## 로컬 명령 프롬프트

연결되지 않은 탭(새 탭 Ctrl+Shift+T, 연결이 끊긴 탭, 탭이 하나도 없을 때)에는 `playterm>` 프롬프트가 뜹니다.
접속 명령은 그 탭에서 바로 연결되고, 연결이 끝나면 다시 프롬프트로 돌아옵니다.

| 명령 | 동작 |
|---|---|
| `ssh [-p 포트] [-l 사용자] [-i 키] [-J 점프호스트] [-X\|-Y] [-L/-R/-D ...] [--cp949] [사용자@]호스트[:포트]` | SSH 접속 (사용자 생략 시 이 PC 의 사용자 이름). `-J` 는 사이트 이름이나 `user@host:port` 의 점프 호스트를 거쳐 접속, `-X` 는 X11 포워딩, `-Y` 는 신뢰하는 X11 포워딩 |
| `telnet 호스트 [포트]` | Telnet 접속 |
| `serial COM3 [속도]` | 시리얼 콘솔 |
| `rdp [사용자@]호스트[:포트]` | 원격 데스크톱 |
| `ping [-t] [-n 횟수] [-w 밀리초] [-l 크기] [-4\|-6] 호스트` | 응답 확인 (Windows `ping` 과 같은 옵션, 기본 4번, `-t` 는 Ctrl+C 로 멈출 때까지, `-c 횟수` 도 가능). 관리자 권한 없이 Windows ICMP API 로 보내고, 끝나면 손실률과 왕복 시간 통계를 보여 줍니다 |
| `open` | 사이트 관리 창 |
| `open 이름\|번호` | 저장된 사이트 접속 (번호는 `sites` 의 번호, 이름 일부만 써도 됨) |
| `sites [검색어]` | 저장된 사이트 목록 |
| `ls [-l] [-a] [경로]`, `dir [/a] [경로]` | 파일 목록 (`*.log` 같은 패턴 가능, `-a`: 숨김 파일 포함) |
| `cd [경로]`, `pwd` | 폴더 이동 (`cd` 만 쓰면 홈, `cd ..`, `cd D:`) / 현재 폴더 |
| `new` / `quick` | 새 사이트 / 빠른 연결 창 |
| `r` | 마지막 연결 다시 접속 |
| `clear`, `exit`, `help` | 화면 지우기, 탭 닫기, 도움말 |

←/→/Home/End 로 줄 편집, ↑/↓ 로 이전 명령, Ctrl+C 로 입력 취소, Ctrl+L 로 화면 지우기.

## 메뉴 · 사이트 관리

- 창 상단 메뉴: **파일 · 편집 · 보기 · 도구 · 탭 · 창 · 도움말**. 단축키가 있는 항목은 메뉴에 함께 표시됩니다.
- **도움말 → 오픈소스 라이선스**: playterm(MIT)과 실행 파일에 포함된 오픈소스 구성 요소 전부의 라이선스를 보여 줍니다(검색, 항목별 라이선스 전문과 소스 저장소).
  목록은 빌드할 때 `cargo metadata` 로 자동으로 만들어지므로 의존성이 바뀌어도 따로 고칠 것이 없습니다.
- **파일 → 사이트 관리** (Ctrl+Shift+S): 왼쪽은 폴더별 사이트 목록(검색), 오른쪽은 선택한 사이트의 설정.
  화면을 덮지 않는 창이라 끌어서 옮겨 두고, 터미널 출력(접속 오류 등)을 보면서 설정을 고칠 수 있습니다. Esc 나 × 로 닫습니다.
  - [새 사이트] / [새 폴더] / [복제] / [삭제], 오른쪽 아래 [연결] / [저장] / [되돌리기]
  - **폴더**는 여러 단계로 만들 수 있습니다(`운영/web`). 폴더를 우클릭하면 이 폴더에 새 사이트 · 새 하위 폴더 · 이름 바꾸기 · 삭제,
    사이트를 우클릭하면 연결 · 복제 · 폴더로 이동 · 삭제, 빈 곳을 우클릭하면 새 사이트 · 새 폴더가 나옵니다.
    폴더 이름을 바꾸면 안의 사이트와 하위 폴더가 함께 옮겨지고, 폴더를 삭제해도 안의 사이트는 지워지지 않고 위 폴더로 옮겨집니다.
  - 트리에서 사이트를 끌면 들어갈 자리에 선이 표시되고, 놓은 순서가 왼쪽 사이트 목록에도 적용됩니다. 순서를 바꾸지 않은 폴더는 이름순입니다.
  - 폴더는 노란 폴더 아이콘, 사이트는 연결 종류 배지(SSH 초록 · TEL 주황 · COM(시리얼) 보라 · RDP 파랑)로 구분합니다. 왼쪽 사이트 목록도 같습니다.
  - **[트리] / [그리드]** 로 보기를 바꿉니다. 그리드는 사이트마다 한 줄(종류 · 이름 · 접속 대상 · 사용자 · 폴더)이며, 고른 보기는 기억됩니다.
  - 저장하지 않고 다른 사이트로 옮기거나 창을 닫으면 저장할지 묻습니다.
  - 목록에서 더블클릭하면 접속하고 창이 닫힙니다.
- 왼쪽 사이트 목록(Ctrl+Shift+B)은 빠른 접속용입니다. [관리] 또는 우클릭 → 편집 으로 사이트 관리 창이 열립니다.
- **파일 → 가져오기 → PuTTY 세션**: PuTTY 에 저장된 세션(레지스트리)을 골라서 사이트로 가져옵니다.
  호스트·포트·사용자·키 파일·인코딩·터미널 타입·포트 포워딩·시리얼 설정을 옮기고, 이미 있는 사이트는 기본으로 선택 해제합니다.
  비밀번호는 PuTTY 가 저장하지 않으므로 옮겨지지 않습니다. rlogin/raw 세션은 건너뜁니다.
- **파일 → 가져오기 → Xshell 세션**: Xshell 의 세션 폴더(`문서\NetSarang Computer\<버전>\Xshell\Sessions`, Xshell 5 는 `%APPDATA%\NetSarang\Xshell\Sessions`)에서
  `.xsh` 파일을 읽어 사이트로 가져옵니다. 폴더를 찾지 못했거나 다른 곳에 있으면 **다른 폴더…** 로 고릅니다. Xshell 의 하위 폴더는 가져올 폴더 안에 그대로 만듭니다.
  SSH·Telnet·시리얼 세션의 호스트·포트·사용자·인코딩·터미널 타입을 옮깁니다. Xshell 이 암호화해 둔 비밀번호, Xshell 안의 사용자 키, 포트 포워딩은
  옮기지 않고 목록에 알려 줍니다. 시리얼 설정은 가져온 뒤 확인하세요.
- **파일 → 가져오기 → SecureCRT 세션**: SecureCRT 의 세션 폴더(`%APPDATA%\VanDyke\Config\Sessions`)에서 `.ini` 파일을 읽어 사이트로 가져옵니다.
  설정 폴더를 옮겼다면 **다른 폴더…** 로 그 안의 `Sessions` 폴더를 고릅니다. 하위 폴더는 가져올 폴더 안에 그대로 만듭니다.
  SSH2·Telnet·시리얼 세션의 호스트·포트·사용자·인코딩·터미널 타입·키 파일 경로를 옮깁니다. **SecureCRT 가 암호화해 둔 비밀번호는 가져오지 않으며**,
  가져오기 창과 가져온 뒤 안내 창에서 알려 줍니다. 처음 연결할 때 비밀번호를 입력하고 '비밀번호 저장' 을 고르면 볼트에 저장됩니다.
  포트 포워딩, 방화벽(프록시) 설정, SecureCRT 전체 설정의 공개 키도 옮기지 않고 목록에 알려 줍니다.
- **탭 색상**: 사이트 관리 창의 "탭 색상" 에서 사이트마다 색(빨강·주황·노랑·초록·청록·파랑·보라·분홍·회색)을 정하면, 그 사이트의 탭에 색이 칠해지고(아래 막대 + 옅은 바탕) 왼쪽 사이트 목록에도 표시됩니다. 운영 서버를 빨강으로 두는 식으로 구분할 때 씁니다.
  열려 있는 탭은 탭 우클릭 → **탭 색상** (또는 탭 메뉴 → 탭 색상) 으로 그 탭만 바꿀 수 있습니다.
- **새 창으로 열기**: 탭 우클릭 (또는 탭 메뉴) → 새 창으로 열기. 같은 프로세스의 새 창으로 탭을 옮깁니다. 기존 연결과 세션 상태를 유지하며, 원래 창에는 해당 탭이 남지 않습니다.
  창들은 사이트 목록과 볼트를 공유합니다. 창 분리는 별도의 보안 경계나 비밀번호 격리 기능이 아닙니다.
  파일 → **새 창** 은 빈 창(로컬 프롬프트)을 엽니다.
- **탭 도킹 (화면 나누기)**: 탭을 끌어서 다른 탭 묶음의 왼쪽·오른쪽·위·아래 가장자리에 놓으면 화면이 나뉘어 여러 세션을 함께 봅니다. 탭 줄 안에 놓으면 그 묶음의 탭이 됩니다.
  나뉜 화면 사이의 경계를 끌어 크기를 바꾸고, 클릭한 창이 현재 탭이 됩니다(파란 테두리). 묶음의 마지막 탭을 닫으면 그 자리는 없어지고, 새 탭은 현재 탭이 있는 묶음에 열립니다.
- **여러 사이트 한 번에 연결**: 왼쪽 사이트 목록에서 **Ctrl+클릭**(하나씩 더하기/빼기)·**Shift+클릭**(범위)으로 여러 사이트를 고르면 목록 아래에 `N개 선택 [연결] [나란히 ▾] [템플릿 저장]` 이 나옵니다(선택한 사이트 우클릭 메뉴에도 있음).
  [연결] 은 탭으로, [나란히] 는 좌우·위아래·격자로 화면을 나눠 엽니다. 저장된 비밀번호는 묻지 않고 그대로 씁니다.
- **템플릿**: 자주 함께 여는 사이트 묶음에 이름을 붙여 저장합니다(선택 후 [템플릿 저장]). 이름, 배치(탭/좌우/위아래/격자), 사이트와 여는 순서를 정하고, 사이트 목록 맨 위 **템플릿** 에서 더블클릭(또는 우클릭 → 모두 연결)으로 한 번에 엽니다.
  우클릭 → 편집 / 삭제. 템플릿은 `sessions.toml` 에 함께 저장되고, 사이트를 지우면 템플릿에서도 빠집니다.

## 화면 설정 · 찾기

- **도구 → 설정**: 언어(시스템 설정 / 한국어 / English / 日本語 / 简体中文 / Español / Português (Brasil) / Deutsch / Français / 繁體中文 / Русский), 화면 테마(시스템 설정 따르기(기본) / 다크 / 라이트), 글꼴, 크기, 색 테마, 스크롤백 줄 수. 바꾸는 즉시 열린 탭에 미리 보이고, [취소] 하면 되돌아갑니다.
  - 글꼴: 이 PC 에 설치된 모든 글꼴(시스템 + 사용자 설치, 고정폭 글꼴이 위에, 목록 안에서 검색 가능) 또는 [파일에서…] 로 TTF/OTF/TTC 파일. 한글은 글꼴에 없으면 맑은 고딕으로 표시합니다.
  - 색 테마: Campbell, One Half Dark/Light, Solarized Dark/Light, Tango Dark, Dracula, Gruvbox Dark
  - 연결 시간 제한 (기본 15초, 3~300초): SSH · Telnet · RDP 서버가 이 시간 동안 응답하지 않으면 연결을 포기합니다. TCP 연결부터 로그인을 마칠 때까지
    (SSH 핸드셰이크·인증, RDP 의 TLS·로그인 포함) 적용되고, 호스트 키 확인이나 비밀번호 입력을 기다리는 시간은 세지 않습니다. 새 연결부터 적용됩니다.
  - 자동 재접속 (기본 끔, 최대 1~100회, 기본 5회): 연결되어 있던 세션이 오류로 끊기면(네트워크 장애, keepalive 응답 없음, 서버 중단) 탭이 스스로 다시 연결합니다.
    시도할 때마다 더 오래 기다립니다(3 · 5 · 10 · 20 · 30초, 이후 60초). 로그아웃(`exit`)이나 직접 연결을 끊은 경우, 처음부터 연결되지 않은 사이트는 다시 연결하지 않습니다.
    기다리는 동안 탭에서 아무 키나 누르면 멈춥니다. 저장된 비밀번호가 열려 있으면 그 비밀번호를 쓰고, 호스트 키 확인이나 로그인 창이 뜨면 자동 시도는 거기서 멈춥니다.
  - 복사 / 붙여넣기: 터미널에서 쓸 키를 고릅니다.
    - 복사: **선택하면 바로 복사**(PuTTY 방식, 기본 끔) · Ctrl+C(선택 영역이 있을 때만, 없으면 ^C) · Ctrl+Shift+C · Ctrl+Insert
    - 붙여넣기: Ctrl+Shift+V · Shift+Insert · Ctrl+V(기본 끔) · **오른쪽 클릭**(PuTTY 방식, 기본 끔 — 켜면 메뉴는 Ctrl+오른쪽 클릭) · **가운데 클릭**(기본 끔)
    - 끈 키는 원격으로 그대로 전달됩니다 (예: Ctrl+V 를 끄면 vim 등에서 ^V 로 쓸 수 있음). 메뉴와 단축키 목록에는 켜 둔 키가 표시됩니다.
    - 대화상자·입력칸에서는 설정과 관계없이 Ctrl+C/V/X, Ctrl/Shift+Insert, Shift+Delete 가 늘 동작합니다.
    - 원격 복사 (OSC 52, 기본 켬): tmux · vim 등 원격 프로그램이 이 PC 클립보드에 쓸 수 있습니다. 지금 보고 있는 탭에서만, 1MB 까지,
      쓸 때마다 화면 아래에 알림이 뜹니다. 원격에서 클립보드를 읽는 것은 항상 막혀 있습니다.
    - 붙여넣기 보호(bracketed paste)가 켜진 프로그램에는 붙여넣는 글 안의 ESC 를 모두 빼고 보내, 붙여넣은 글이 명령으로 바로 실행되지 않게 합니다.
    - 붙여넣기 확인 (기본 켬): 붙여넣기 보호가 없는 곳에 여러 줄을 붙여넣으면 줄마다 명령이 실행될 수 있어, 내용을 미리 보여 주고 확인을 받습니다.
    - 터미널에서 복사하면 화면 아래에 `복사됨 · 104자 · 3줄 “pla…~>”` 처럼 글자 수·줄 수와 앞뒤 3글자가 잠깐 올라왔다 사라집니다
      (줄바꿈은 ⏎, 탭은 → 로 표시). 엉뚱한 범위를 복사했는지 바로 알 수 있습니다.
- **상태 표시줄** (창 아래, 보기 → 상태 표시줄로 켜고 끔): 연결 상태, 접속 대상, 인코딩, 로그 기록 중 표시,
  터미널 크기(열×행), 이 연결에서 받은/보낸 데이터(↓/↑, 암호화 해제 후 바이트), Caps Lock · Num Lock 상태.
- **커서 모양과 색** (도구 → 설정 → 터미널): 블록(기본) · 네모 상자 · 밑줄 · 가운데 줄 · 세로 막대 · 엑스 표시 중에서 고르고, 색은 테마 색이나 직접 고른 색을 씁니다.
  프로그램이 모양(DECSCUSR)이나 색(OSC 12)을 요청하면 그것을 따릅니다. 모양은 전체 화면 프로그램을 나오거나 연결이 끊기면 설정으로 돌아옵니다.
- **커서 깜빡임** (도구 → 설정 → 터미널, 기본 켬): 입력 중에는 커서가 계속 보이고, 다른 창으로 옮기면 깜빡임을 멈춥니다.
  프로그램이 고정 커서나 깜빡이는 커서를 요청하면(DECSCUSR, vim 등) 그대로 따르며, 설정을 끄면 항상 고정됩니다.
- **링크 열기** (도구 → 설정 → 터미널, 기본 켬): **Ctrl+클릭**(macOS 는 Cmd+클릭)으로 터미널의 `http://` · `https://` 주소를 기본 브라우저로 엽니다.
  키를 누른 채 마우스를 올리면 밑줄과 손가락 커서, 주소가 보입니다. 줄바꿈으로 이어진 주소도 하나로 인식하고, 주소 뒤의 마침표·쉼표·닫는 괄호는 빼며,
  OSC 8 하이퍼링크(`ls --hyperlink` 등)도 엽니다. `file:` · `javascript:` 등 다른 형식은 열지 않습니다.
  마우스를 쓰는 프로그램(vim `mouse=a`, tmux) 안에서도 링크 위의 Ctrl+클릭은 링크를 엽니다.
- 글꼴 크기: **Ctrl+휠**, **Ctrl+= / Ctrl+- / Ctrl+0** (보기 메뉴에도 있음). 바꾼 크기는 저장됩니다.
- **찾기 (Ctrl+Shift+F)**: 화면과 스크롤백에서 글자를 찾습니다. Enter 로 위(이전 출력), Shift+Enter 로 아래.
  보이는 일치 항목은 노란색, 현재 항목은 선택 영역으로 표시되어 바로 복사할 수 있습니다. 소문자로만 쓰면 대소문자를 구분하지 않습니다.

## 자동 로그인

사이트 관리 창의 **자동 로그인** 에서 "프롬프트 → 입력" 단계를 정해 두면, 접속 후 그 프롬프트가 나올 때 자동으로 입력합니다.
Telnet 장비·시리얼 콘솔의 로그인이나, SSH 로그인 뒤의 명령(`sudo -i` 등)에 씁니다.

| 기다릴 문자열 | 보낼 내용 |
|---|---|
| `login:` (또는 `Username:`) | `{user}` |
| `Password:` | `{password}` |

- 화면의 줄이 **기다릴 문자열로 끝나면** 보낼 내용과 Enter 를 입력합니다 (대소문자 무시). "Last login: ..." 같은 줄에는 반응하지 않습니다.
- `{user}` 는 사이트의 사용자 이름, `{password}` 는 볼트에 저장된 비밀번호로 바뀝니다 (Telnet·시리얼 사이트도 사용자 이름과 비밀번호를 저장할 수 있습니다).
- 단계는 순서대로 한 번씩 실행되고, 다음 단계는 새 줄이 나온 뒤에 확인합니다. 직접 입력을 시작하면(Enter 만 누르는 것은 제외) 자동 로그인은 멈춥니다.
- 다음 프롬프트가 1분 안에 나오지 않으면 멈춥니다. 한참 뒤에 나온 `Password:`(다른 프로그램의 출력 등)에 비밀번호를 입력하지 않기 위해서입니다.
- 비밀번호가 저장되어 있지 않으면 그 단계에서 멈추고 알려 줍니다.

## 동시 입력

여러 장비에 같은 명령을 넣을 때 씁니다. **Ctrl+Shift+I** (또는 탭 메뉴 → 모든 탭에 동시 입력) 로 켜고 끕니다.

- 켜져 있으면 지금 탭에서 치는 키·붙여넣기가 **연결된 다른 탭에도 똑같이** 입력됩니다. 각 탭의 인코딩과 커서 키 모드에 맞춰 보냅니다.
- 탭 바에 주황색 `동시 입력 켜짐 · 다른 탭 N개` 와 [끄기] 가 표시되고, 함께 입력되는 탭은 제목이 주황색입니다.
- 특정 탭을 빼려면 탭 우클릭 → **동시 입력에 포함** 체크를 해제합니다. 연결되지 않은 탭(로컬 명령 프롬프트)은 받지 않습니다.

## 명령 입력창

터미널 아래에 명령을 미리 써 두고 보내는 입력창입니다. 보기 → **명령 입력창** 또는 **Ctrl+Shift+M** 으로 켜고 끕니다(다음 실행에도 유지).

- **Enter** 로 보내고, **Shift+Enter** 로 줄을 바꿉니다. 여러 줄은 한 줄씩 Enter 와 함께 입력됩니다. 비워 두고 Enter 를 누르면 Enter 만 보냅니다.
- **↑ / ↓** 로 이전에 보낸 내용을 다시 불러옵니다.
- 보낼 곳: **현재 탭**(동시 입력이 켜져 있으면 그 탭들도) 또는 **모든 탭**(연결된 탭 전부, '동시 입력에 포함' 을 끈 탭 제외).

## 접속 유지 · 절전 방지

오래 켜 둔 세션이 끊기지 않도록 사이트마다 **접속 유지** 를 정합니다 (사이트 관리 창 → 접속 유지). 정한 시간 동안 보낸 것이 없을 때만 보냅니다.

| 방식 | 보내는 것 | 막아 주는 끊김 |
|---|---|---|
| 프로토콜 신호 (기본, 60초) | SSH keepalive 요청, Telnet `IAC NOP` | 방화벽·공유기·서버의 무통신 끊김. 응답 없는 SSH 연결도 알아챔 |
| 문자열 입력 | 정한 문자열을 입력한 것처럼 (기본 `\x20\b` = 스페이스+백스페이스) | 장비·셸의 입력 대기 자동 로그아웃 (Cisco `exec-timeout`, `TMOUT`) |
| 끔 | 없음 | |

- 문자열에는 `\r`(Enter), `\n`, `\t`, `\b`(백스페이스), `\e`(Esc), `\\`, `\xHH` 를 쓸 수 있습니다. 스페이스+백스페이스는 치던 명령을 건드리지 않지만, `--More--` 같은 페이저에서는 스페이스가 다음 쪽으로 넘깁니다.
- 시리얼에는 프로토콜 신호가 없으므로 문자열 입력을 쓰세요.

**절전 방지** (설정 → 절전 방지): 연결된 세션이 있는 동안 Windows 가 유휴 상태로 절전에 들어가 연결이 끊기는 것을 막습니다.
기본값은 "연결 중에는 절전 모드 안 함" 이고, "화면도 켜 둠" 이나 "끔" 을 고를 수 있습니다. 동작 중에는 상태 표시줄에 `절전 방지` 가 보입니다.
덮개를 닫거나 직접 절전을 고르면 그대로 절전합니다.
Windows 노트북에서 외장 모니터 없이 덮개를 닫으면 절전 방지와 아래의 화면보호기 진입 방지가 일시 중단되고, 덮개를 열면 다시 동작합니다.

**화면보호기 진입 방지** (도구 메뉴, 체크 상태는 다음 실행에도 유지): 켜 두면 연결 여부와 관계없이 화면보호기가 켜지지 않습니다.
Windows에서는 30초 넘게 입력이 없으면 제자리 마우스 이동(움직이지 않는 0 거리 입력)을 보내 유휴 시간을 초기화합니다.
macOS에서는 기능을 켜 둔 동안 시스템에 디스플레이 유휴 방지를 요청합니다. 상태 표시줄의 `화면보호기 방지`를 클릭해 기능을 켜거나 끌 수 있습니다. 체크 표시가 있으면 켜진 상태입니다.

## 인코딩 자동 감지

사이트의 인코딩을 **자동 감지**(새 사이트의 기본값)로 두면, 받은 출력이 UTF-8 인지 CP949 인지 스스로 판단합니다.
한글이 두어 글자 나오면 결정되고, CP949 로 결정되면 그전에 깨져 보이던 출력도 다시 그립니다(연결 전 프롬프트 줄은 글자만 유지).
상태 표시줄에 `CP949 (EUC-KR) (자동 감지)` 처럼 표시됩니다. 인코딩을 직접 지정하면 감지하지 않습니다.

Shift_JIS·EUC-JP·GBK·GB18030·Big5·Windows 코드 페이지·ISO-8859 등도 사이트별로 선택할 수 있습니다.
UI 언어는 기본으로 OS 설정을 따르며, 설정에서 고른 언어는 재시작해도 유지합니다. 지원하지 않는 OS 언어는 영어로 표시합니다.
[언어 및 인코딩 지원 범위](docs/i18n.md)를 참고하세요.

## 시리얼 · 로그

- 연결 창에서 프로토콜 **Serial** → COM 포트(목록/직접 입력), 속도, 데이터 비트, 패리티, 정지 비트, 흐름 제어.
- 탭 우클릭 → **BREAK 신호 보내기** (시리얼: 300ms line break, Telnet: `IAC BRK`) — 장비 ROMMON 진입·비밀번호 복구용.
- 세션 로그: 사이트 관리 창의 "세션 로그" 에서 자동 기록을 켜거나, 탭 우클릭 → 로그 메뉴에서 수동으로 시작/중지.
  - 텍스트: 제어 문자·색상 코드를 뺀 출력 (UTF-8, 줄마다 시각 표시 선택)
  - 원본: 받은 바이트 그대로
  - 기본 폴더: `문서\playterm-logs`, 파일 이름: `세션이름_YYYYMMDD_HHMMSS.log`

세션 로그는 암호화하지 않은 평문 파일에 추가 기록되며, 자동 순환이나 보존 기간 제한이 없습니다. 출력에 비밀번호·토큰 등 민감 정보가 포함될 수 있으므로 파일 접근 권한과 보관·삭제 정책을 직접 관리하세요.

## SFTP · 포트 포워딩

- **SFTP 탐색기 (옆 패널)**: 도구 → SFTP 탐색기, 탭 바의 [SFTP], 또는 **Ctrl+Shift+X** (Ctrl+Shift+E 도 됨). 창 오른쪽에서 패널이 밀려 나와 터미널 옆에 붙고, 지금 탭의 원격 파일을 보여 줍니다(탭을 바꾸면 따라 바뀜).
  업로드 / 폴더 업로드 / 다운로드 / 새 폴더 / 삭제 버튼, 더블클릭으로 폴더 열기·파일 다운로드, 탐색기에서 끌어다 놓아 업로드. 패널 왼쪽 가장자리를 끌어 폭을 바꿀 수 있습니다.
- 다운로드는 옆에 임시 파일(`.이름.….part`)로 받은 뒤 다 받으면 바꿔 넣으므로, 실패하거나 취소해도 원래 있던 파일은 그대로입니다.
  서버가 준 이름이 이 PC 에 쓸 수 없거나 폴더 밖을 가리킬 수 있으면(`..`, `\`, `:`, `CON` 같은 장치 이름 등) 받지 않고 알려 줍니다.
- SFTP 탐색기는 **터미널(셸)의 현재 디렉터리**에서 열립니다. **[터미널 위치]** 버튼으로 언제든 그 위치로 다시 갑니다.
  같은 SSH 연결에 보이지 않는 채널을 하나 더 열어 셸 프로세스의 디렉터리(`/proc/<셸>/cwd`)를 읽으므로, 셸 설정이 필요 없고 터미널에는 아무것도
  입력되지 않습니다. 중첩된 셸(`bash` 안의 `bash`)도 따라갑니다. Linux 서버에서 동작하며, 알 수 없으면(다른 OS, `sudo` 로 바뀐 사용자의 셸 등)
  로그인 디렉터리에서 엽니다.
- 다운로드가 끝나면 전송 목록에 **[폴더 열기]** 가 생겨, 받은 파일이 선택된 상태로 Windows 탐색기(macOS: Finder)가 열립니다.
- 파일 목록은 아이콘으로 구분합니다: 폴더는 노란 폴더, 파일은 종류별 색 띠(이미지 초록 · 압축 보라 · 코드 파랑 · 스크립트 주황 · 설정 청록 · 문서 빨강 · 미디어 분홍 · 실행 파일 진한 빨강, 텍스트·기타는 줄무늬).
  심볼릭 링크는 작은 화살표가 붙고, 숨김 파일(. 으로 시작)은 흐리게 보입니다.
  폴더 이동, 업로드(파일/폴더, 패널에 끌어다 놓기), 다운로드(폴더는 통째로), 새 폴더, 이름 바꾸기, 삭제, 전송 진행률/취소.
- **여러 개 선택**: Ctrl+클릭(하나씩 더하기/빼기), Shift+클릭(범위), Ctrl+A 또는 목록 머리의 체크박스(모두). [다운로드 (N)] · [삭제 (N)] 와
  우클릭 메뉴의 '선택한 N개 다운로드/삭제' 가 선택한 항목 전부에 적용됩니다. 여러 개를 받을 때는 받을 폴더를 한 번 고릅니다.
  목록을 클릭한 뒤에는 Delete 로 삭제(확인 후), Esc 로 선택 해제를 합니다.
- 포트 포워딩은 사이트 관리 창의 "포트 포워딩" 에서 설정하며, 접속하면 자동으로 시작됩니다.
  - 로컬 (L): 이 PC 의 포트 → 서버에서 대상으로 연결
  - 원격 (R): 서버의 포트 → 이 PC 에서 대상으로 연결
  - 동적 (D): 이 PC 에 SOCKS5 프록시

## 매크로

**도구 → 매크로** 또는 명령 입력창(Ctrl+Shift+M)의 **[매크로]** 에서 이름 붙인 명령 묶음을 실행합니다. 지금 탭에, 동시 입력이 켜져 있으면 함께 받는 탭에도(명령 입력창은 고른 대상 탭에) 입력합니다. **매크로 관리…** 에서 만들고 고칩니다.

```text
# 주석
terminal length 0     ← 줄마다 그대로 입력하고 Enter
@wait #               ← 출력에 '#' 이 나올 때까지 기다림 (대소문자 무시)
show running-config
@timeout 60           ← 이후 @wait 가 기다리는 시간(초, 기본 30). 넘기면 매크로를 멈추고 알림
@sleep 1.5            ← 잠깐 멈춤(초)
@send y               ← Enter 없이 입력,  @enter ← Enter 만,  @@로 시작 ← '@' 로 시작하는 줄
@if down              ← 마지막으로 입력한 뒤의 출력에 'down' 이 있으면 (@ifnot: 없으면) @else / @end 까지 실행
no shutdown
@else
@fail 이미 켜져 있음   ← 여기서 실패로 끝내고 알림 (@stop: 그냥 끝냄)
@end
enable
@wait Password:
{password}            ← 그 탭의 비밀번호 ({user}: 사용자). 볼트에 저장됐거나 접속할 때 입력한 것
```

- 실행 중에는 터미널에 표시되고, 키를 누르거나 **도구 → 매크로 → 실행 중인 매크로 중지** 로 멈춥니다.
- 사이트 설정의 **연결 후 매크로** 로 고른 매크로는 연결되고 자동 로그인이 끝나면 실행됩니다(다시 연결할 때도).
- 매크로는 설정 파일(`settings.toml`)에 그대로 저장되므로 비밀번호를 직접 적지 말고 `{password}` 를 쓰세요.

## ZMODEM 받기 (sz)

- 서버에서 `sz 파일...` 을 실행하면 터미널이 ZMODEM 전송을 알아채고 파일을 이 PC 로 받습니다. SSH · Telnet · 시리얼 모두 됩니다(서버에 lrzsz 필요).
- 저장 위치는 **도구 → 설정 → ZMODEM 받을 폴더** (기본은 Windows 의 다운로드 폴더). 같은 이름의 파일이 있으면 덮어쓰지 않고 `이름 (1).확장자` 로 저장합니다.
- **받을 때마다 저장할 폴더 묻기**(기본 켜짐)를 켜 두면 받기가 시작될 때 폴더를 고르는 창이 뜹니다(마지막에 고른 폴더에서 시작).
  `sz` 는 20초쯤 응답이 없으면 포기하므로, 고르는 동안에도 임시 폴더에 받아 두었다가 받기와 선택이 모두 끝나면 고른 폴더로 옮깁니다. 창을 취소하면 받기를 취소하고 받은 파일을 지웁니다.
- 받는 동안 터미널에 파일별 진행률이 나오고, 끝나면 받은 파일과 저장 위치를 알려 줍니다. **Ctrl+C**(또는 Esc, Ctrl+X)로 취소합니다.
  취소한 뒤 서버가 이미 보낸 전송 데이터는 화면에 뿌리지 않고 버리며, 그 뒤의 셸 프롬프트만 보여 줍니다.
- 데이터 블록마다 CRC(16/32비트)를 확인해 깨진 부분은 그 위치부터 다시 받고, 끝까지 받은 파일만 남깁니다(받는 중의 파일은 임시 이름으로 쓰다가 마지막에 이름을 붙임).
  취소하거나 연결이 끊기면 받던 파일은 지웁니다. 서버가 보낸 파일 이름은 경로를 떼고 Windows 에서 쓸 수 없는 문자를 바꿔, 받을 폴더 밖에 저장되지 않습니다.
- 서버가 이 PC 에서 명령을 실행하라고 요청하는 ZCOMMAND 는 거부합니다.

## ZMODEM 보내기 (rz)

- 서버에서 `rz` 를 실행하면 보낼 파일을 고르는 창이 뜹니다(여러 개 선택 가능). 고르지 않고 닫으면 취소합니다. SFTP 가 없는 장비(텔넷·시리얼로 붙는 네트워크 장비, 임베디드 보드)에 파일을 올릴 때 쓰세요.
- 보내는 동안 파일마다 진행률이 표시되고, **Ctrl+C**(또는 Ctrl+X, Esc)로 취소합니다. 서버가 건너뛴 파일(같은 이름이 있을 때 등)은 표시해 줍니다.
- 서버가 이미 일부를 가지고 있으면(`rz -r`) 그 뒤부터 이어 보내고, 오류가 나면 서버가 요청한 위치부터 다시 보냅니다.

## 원격 데스크톱 (RDP)

Windows 원격 데스크톱 서버에 접속해 탭 안에 화면을 그립니다 (mstsc 를 띄우지 않고 playterm 이 직접 접속).
사이트 관리 창에서 프로토콜 **RDP** 를 고르거나, 프롬프트에서 `rdp [사용자@]호스트[:포트]`, 명령줄에서 `playterm rdp://사용자@호스트`.

- 연결: TCP → TLS → **NLA (CredSSP/NTLM)**. 사용자는 `사용자` 또는 `DOMAIN\사용자`. 비밀번호가 없거나 틀리면 묻고(3번까지), 비밀번호 창의 '비밀번호 저장' 으로 볼트에 저장할 수 있습니다.
- **서버 인증서**: RDP 서버는 대개 자체 서명 인증서라서, SSH 호스트 키처럼 처음 접속할 때 지문(SHA-256)을 보여 주고 신뢰하면 `known_rdp_hosts` 에 기억합니다. 나중에 인증서가 바뀌면 접속을 거부합니다.
- **화면 크기**: 기본은 '탭 크기에 맞춤' — 창이나 사이트 목록·SFTP 패널로 탭 크기가 바뀌면 원격 해상도도 따라 바뀝니다(디스플레이 제어 채널을 지원하는 서버). 1920×1080 같은 고정 크기도 고를 수 있고, 탭보다 크면 비율을 유지해 줄여 보입니다.
- **키보드**: 글자(한글 IME 포함)는 유니코드로 보내 원격 키보드 배열과 관계없이 그대로 입력되고, Enter·방향키·F1~F12·Ctrl/Alt 조합은 키(스캔 코드)로 보냅니다. playterm 단축키(Ctrl+Shift+…, Ctrl+Tab, Alt+←/→, F11)는 원격으로 가지 않습니다.
- **마우스**: 이동·왼쪽/오른쪽/가운데 버튼·휠. 원격 커서를 화면에 그려 보여 줍니다.
- **클립보드 공유 (Windows 전용)** (사이트 설정, 기본 켬): Windows 클립보드와 원격 클립보드를 맞춰 복사·붙여넣기가 됩니다.
- 명령 입력창·동시 입력으로 보낸 글자도 RDP 탭에 입력됩니다.
- **소리** (사이트 설정, 기본 켬): 원격 컴퓨터의 소리를 이 PC 의 기본 출력 장치로 재생합니다(mstsc 의 "이 컴퓨터에서 재생"). 끄면 서버에 소리를 보내지 말라고 알립니다.
- **폴더 공유 (Windows 전용)** (사이트 설정): 고른 폴더가 원격 데스크톱의 "내 PC" 에 드라이브로 보입니다(mstsc 의 "로컬 리소스 → 드라이브"). **읽기 전용** 을 켜면 원격에서 파일을 바꾸거나 지울 수 없습니다. 원격은 공유 폴더 안만 볼 수 있습니다: `..`, 장치 경로, 폴더 밖을 가리키는 바로 가기·정션은 열지 않습니다. 폴더가 없으면(빼 둔 USB 등) 공유 없이 연결합니다.
- **프린터 (Windows 전용)** (사이트 설정, 기본 끔): 원격에서 이 PC 의 기본 프린터로 인쇄합니다. 원격 컴퓨터에 같은 이름의 프린터 드라이버가 있어야 프린터가 보입니다(mstsc 의 Easy Print 는 아직 없음).
- **RD 게이트웨이** (사이트 설정): 회사 RD 게이트웨이(HTTPS, 기본 443)를 거쳐 연결합니다. 주소는 `gateway.example.com` 또는 `gateway.example.com:8443`. 게이트웨이 사용자를 비워 두면 사이트와 같은 사용자·비밀번호로 로그인하고, 적으면 연결할 때 그 계정의 비밀번호를 묻습니다. 게이트웨이 인증서는 Windows 가 신뢰하는 인증서여야 합니다(mstsc 와 같음, 자체 서명 인증서는 거부). 원격 데스크톱 자체의 인증서는 지금처럼 `known_rdp_hosts` 에 고정합니다. 게이트웨이 정책이 클립보드·폴더·프린터 공유를 막으면 그것들을 끄고 알려 줍니다. 게이트웨이의 동의 안내문은 보여 주지 않고 수락됩니다.
- 아직 지원하지 않는 것: 마이크 입력, Kerberos(도메인 환경에서도 NTLM 으로 인증).

테스트용 RDP 서버: `tools\dev-rdpd` (`cargo run --release` → 127.0.0.1:3389, tester / secret). 화면에 마우스를 따라가는 십자선을 그리고, 받은 키보드·마우스 입력을 출력합니다.

## 점프 호스트 (ProxyJump)

사이트 설정(빠른 연결은 고급 설정)의 **점프 호스트** 에 저장된 사이트 이름이나 `user@host:port` 를 넣으면, 그 서버(bastion)에 먼저
SSH 로 접속한 뒤 그 연결 안의 채널로 대상 서버에 접속합니다 (OpenSSH 의 `ProxyJump` / `-J` 와 같은 방식). 로컬 프롬프트에서는 `ssh -J bastion db01`.
- 사이트 이름을 쓰면 그 사이트의 키, 저장된 비밀번호(볼트가 열려 있을 때), 그 사이트의 점프 호스트까지 씁니다 (A → B → 대상, 최대 4단계).
- `user@host:port` 에서 사용자를 빼면 대상 사이트의 사용자, 포트를 빼면 22 를 씁니다. 로그인은 에이전트·기본 키, 안 되면 입력 창으로.
- 점프 호스트와 대상 서버의 호스트 키는 각각 known_hosts 로 확인합니다.

## X11 포워딩

SSH 사이트 설정(고급)의 **X11 포워딩** 을 켜거나 로컬 프롬프트에서 `ssh -X 호스트` 로 접속하면, 서버에서 실행한 X 프로그램(xterm, 설치 도구 등)이 이 PC 의 X 서버에 뜹니다.
- Windows에서는 `PLAYTERM_XAUTH` 환경변수에 신뢰하는 `xauth.exe`의 절대 경로를 지정해야 쿠키를 조회·생성할 수 있습니다. 현재 폴더나 PATH에서 실행 파일을 찾지 않습니다. macOS/Linux에서도 이 변수로 절대 경로를 지정할 수 있습니다.
- 이 PC 에 X 서버가 실행 중이어야 합니다: Windows 는 VcXsrv·Xming(기본 `localhost:0.0`), macOS 는 XQuartz. 없으면 연결할 수 없다는 안내가 나옵니다.
- 표시할 곳은 사이트의 DISPLAY 칸(비우면 이 PC 의 `DISPLAY`, 없으면 `localhost:0.0`).
- 서버에는 임의로 만든 쿠키를 알려 주고, 그 쿠키를 가진 연결만 X 서버로 이어 줍니다(이 세션의 프로그램만).
- 기본(`-X`)은 **신뢰하지 않는(untrusted)** 권한입니다: `xauth` 로 제한된 쿠키를 만들어, 서버의 프로그램이 다른 창이나 키 입력을 엿보지 못하게 합니다.
  만들 수 없으면(`xauth` 가 없거나 X 서버가 SECURITY 확장을 지원하지 않음 — VcXsrv·Xming 은 대개 여기 해당) X 연결을 막고 알려 줍니다.
- 사이트 설정의 **신뢰 (-Y)** (또는 `ssh -Y`)를 켜면 실제 쿠키(없으면 인증 없이)로 이어 주어, 서버의 X 프로그램이 이 PC 화면 전체와 키 입력에 접근할 수 있습니다. 믿는 서버에만 켜세요.

**양자 내성 키 교환:** SSH 키 교환은 양자 컴퓨터에도 안전한 ML-KEM 하이브리드를 가장 먼저 제안합니다. 순서는 `mlkem768x25519-sha256`(X25519MLKEM768, OpenSSH 10의 기본값), `mlkem768nistp256-sha256`, `mlkem1024nistp384-sha384`이고, 서버가 이를 지원하지 않으면 `curve25519-sha256` 등 기존 방식으로 연결합니다. 별도 설정은 없으며 점프 호스트에도 같게 적용됩니다. `sntrup761x25519-sha512`는 지원하지 않습니다.

사이트의 고급 설정에서 **이전 SSH 장비 호환**을 켜면 해당 사이트에만 `diffie-hellman-group14-sha1`, `diffie-hellman-group1-sha1`, AES-CBC와 HMAC-SHA1을 추가로 허용합니다. 기본값은 끔이며 현대적인 알고리즘을 먼저 시도합니다. 필요한 구형 장비에만 사용하세요. 3DES는 지원하지 않습니다. 점프 호스트도 필요한 경우 그 사이트에서 따로 켜야 합니다.

## SSH 인증 순서

사이트의 고급 설정에서 **사용자 인증서**에 OpenSSH 사용자 인증서(`*-cert.pub`)를 지정할 수 있습니다. 일치하는 개인 키 파일 또는 에이전트의 키로 서명합니다. 비워 두면 개인 키 경로 뒤에 `-cert.pub`를 붙인 파일을 자동으로 찾습니다. 에이전트가 제공하는 인증서는 일반 키보다 먼저 시도합니다. CA·principal·유효 기간·권한의 최종 검증은 SSH 서버가 담당합니다.

명시한 인증서 파일을 읽거나 해석할 수 없으면 연결 오류를 표시합니다. 명시한 인증서가 거부되어도 같은 키를 일반 공개 키로 바꿔 제출하지 않습니다. 자동으로 찾은 인증서나 에이전트 인증서가 거부되면 일반 키를 계속 시도할 수 있으며, 서버가 요구하는 OTP 등 추가 인증도 지원합니다. 인증서를 사용해도 로컬 RSA 개인 키 서명 차단은 유지됩니다.

**SSH 에이전트 포워딩 (-A)**은 기본으로 꺼져 있습니다. 켜면 원격 서버가 이 PC의 에이전트에 인증 서명을 요청할 수 있으므로 신뢰하는 사이트에서만 사용하세요. 이 옵션은 로그인에 에이전트를 사용하는 옵션과 독립적이며, 대상의 대화형 세션에만 적용되고 점프 호스트에는 전달하지 않습니다. Windows는 `SSH_AUTH_SOCK`의 named pipe 또는 OpenSSH 에이전트·Pageant, Unix는 `SSH_AUTH_SOCK`을 사용합니다. 연결마다 에이전트를 선택하고, 세션 종료 시 포워딩 연결을 해제합니다. 에이전트가 없거나 서버가 포워딩을 거부하면 연결 오류로 알립니다.

로컬 프롬프트에서는 `ssh -A user@host`로 에이전트 포워딩을 켜고 `-a`로 끕니다. 사용자 인증서 파일은 사이트 설정에서 지정하거나 `-i` 개인 키 옆에 `-cert.pub` 파일로 둡니다.

GSSAPI/Kerberos와 PKCS#11·FIDO2의 앱 직접 연동은 아직 지원하지 않습니다. 외부 에이전트가 관리하는 장치의 호환성은 해당 에이전트와 실제 장치에서 별도로 확인해야 합니다 (#247).

SSH 호스트 인증서는 `known_hosts`에 신뢰하는 CA를 등록해 사용합니다. CA 범위·만료·호스트 이름·폐기 검증과 [설정 방법](docs/ssh-host-certificates.md)을 확인하세요. 저장된 SSH 키와 RDP 지문은 도구 → 저장된 호스트 키·인증서에서 관리합니다.

1. 세션에 지정한 키 파일 (OpenSSH 형식 / PuTTY `.ppk`). 암호가 걸려 있으면 passphrase 를 묻되, 사이트에 저장된 비밀번호가 있으면 먼저 그 비밀번호로 로그인하고 서버가 거부할 때만 passphrase 를 묻습니다
2. SSH 에이전트 — `SSH_AUTH_SOCK` 이 named pipe 이면 그것, 아니면 Windows OpenSSH 에이전트(`\\.\pipe\openssh-ssh-agent`), 그다음 Pageant (macOS 에서는 `SSH_AUTH_SOCK` 소켓)
3. 기본 키 파일 `~/.ssh/id_ed25519`, `id_ecdsa`, `id_rsa` (있을 때만)
4. 저장된 비밀번호
5. keyboard-interactive / 비밀번호 입력

키를 먼저 통과한 뒤 서버가 `password` 방식을 추가로 요구하면(예: `AuthenticationMethods publickey,password`) 저장된 계정 비밀번호를 다시 묻지 않고 사용합니다. 비밀번호를 먼저 통과한 뒤 묻는 일회용 코드(OTP) 등 keyboard-interactive 추가 인증에는 저장된 비밀번호를 보내지 않습니다.

RSA 개인 키 파일(`id_rsa` 포함)도 다른 키처럼 서명에 씁니다. 서버가 알리는 `rsa-sha2-512`/`rsa-sha2-256`으로 서명하며, 서명 구현은 RUSTSEC-2023-0071이 패치된 `rsa 0.10.0`입니다. v0.7.0–v0.8.8에서 RSA 파일 서명을 막았던 경위는 [RSA 대응 기록](docs/security-rsa-223.md)에 있습니다.

비밀번호 칸(로그인, 키 암호, 내보내기 마스터 비밀번호, 사이트의 비밀번호)에서는 입력기(IME)를 끕니다. 터미널에서 한글을 쓰던 상태여도
비밀번호는 영문으로 입력되므로, 가려진 칸에 `ㄴㄷㅊㄱㄷㅅ` 이 들어가 로그인이 실패하는 일이 없습니다. 창이 닫히면 한/영 상태는 그대로 돌아옵니다.

사용자 이름을 잘못 넣었으면 비밀번호 입력 창의 **사용자** 칸에서 고칠 수 있습니다. SSH 서버는 인증 도중 사용자 변경을 허용하지 않으므로 새로 연결해서 그 사용자로 로그인하며, 저장된 사이트라면 **사이트 정보에도 저장** 을 체크해 사이트의 사용자 이름도 바꿀 수 있습니다.

비밀번호 입력 창의 **비밀번호 저장** 을 체크하면(저장된 사이트에서), 로그인에 성공한 뒤에 그 비밀번호를 볼트에 저장하고 사이트를 '비밀번호 저장' 으로 바꿉니다. 틀린 비밀번호는 저장되지 않습니다.
비밀번호를 먼저 통과한 뒤 묻는 일회용 코드(OTP) 같은 추가 인증에는 저장된 비밀번호를 보내지 않고, 그 값을 비밀번호로 저장하지도 않습니다.

저장된 비밀번호의 키는 OS 키체인에 두므로(키체인이 없는 Linux 에서는 설정 폴더의 권한 0600 파일) 접속·재접속할 때 마스터 비밀번호를 묻지 않습니다.
이전 버전에서 마스터 비밀번호로 만든 볼트는 처음 한 번만 마스터 비밀번호를 물은 뒤 키체인 키로 다시 암호화하며, 그 뒤로는 묻지 않습니다. 그 창의 '마스터 비밀번호를 잊었나요?' 로 초기화하면 기존 파일은 `vault.toml.bak` 으로 남겨 둡니다.

**파일 → 사이트 내보내기…** 는 사이트 목록과 저장된 비밀번호를 `.ptsites` 파일 하나로 내보냅니다. 이때 정한 마스터 비밀번호(8자 이상)로 파일 전체를 암호화합니다.
**파일 → 가져오기 → 내보낸 playterm 사이트…** 로 그 파일을 고르고 같은 마스터 비밀번호를 넣으면, 가져올 사이트를 고른 뒤 비밀번호까지 이 PC 의 볼트에 넣습니다. 이미 있는 사이트(같은 주소)는 기본으로 체크가 해제됩니다.

## 업데이트

시작할 때 GitHub 의 최신 릴리스를 확인해 새 버전이 있으면 알려 줍니다(**도구 → 설정 → 업데이트** 에서 끌 수 있고, **도움말 → 업데이트 확인** 으로 언제든 확인).
**업데이트** 를 누르면 이 PC 용 zip(x64 / ARM64)을 받아 릴리스의 `SHA256SUMS.txt` 와 비교하고, 그 파일의 Ed25519 서명이 앱에 들어 있는 공개 키와
맞는지 확인한 뒤에만 `playterm.exe` 를 바꿉니다. 지금보다 새 버전만 설치합니다(버전은 서명된 파일 이름에 들어 있음).
실행 중인 exe 는 `playterm.exe.old` 로 옮겨 두었다가 다음 시작 때 지우며, 새 버전은 다시 시작하면 적용됩니다(**지금 다시 시작** 또는 나중에).
**나중에** 를 고르면 메뉴 막대 오른쪽의 **⬆ 새 버전** 으로 다시 열 수 있고, **이 버전 건너뛰기** 를 고르면 그 버전은 다시 알리지 않습니다.
exe 가 쓰기 권한이 없는 폴더(예: `Program Files`)에 있으면 설치할 수 없으니 릴리스 페이지에서 직접 받으세요.
macOS 에서는 서명된 `playterm.app` 을 앱이 직접 바꾸지 않고, **다운로드 페이지 열기** 로 릴리스 페이지를 엽니다.
Linux 에서는 새 버전을 확인하지 않으니 [릴리스 페이지](https://github.com/playok/playterm/releases)에서 직접 받으세요.

## 설정 파일

`%APPDATA%\playterm\config\` (환경변수 `PLAYTERM_CONFIG_DIR` 로 변경 가능 — 포터블 사용)

| 파일 | 내용 |
|---|---|
| `sessions.toml` | 저장된 세션과 템플릿 (비밀번호 없음) |
| `settings.toml` | 언어, 화면 테마, 글꼴, 크기, 색 테마, 스크롤백, 링크 열기, 상태 표시줄, 명령 입력창, 절전 방지, 화면보호기 진입 방지, 연결 시간 제한, 자동 재접속, 복사 / 붙여넣기 키, 사이트 관리 보기(트리/그리드), ZMODEM 받을 폴더 · 받을 때마다 묻기, 매크로, 업데이트 확인 / 건너뛴 버전 |
| `vault.toml` | 저장된 비밀번호. OS 키체인에 둔 무작위 키로 XChaCha20-Poly1305 암호화(이전 버전의 마스터 비밀번호 볼트는 처음 한 번 변환). 비밀번호마다 저장할 때의 접속 대상(프로토콜·사용자·호스트·포트)도 함께 암호화해 두어, `sessions.toml` 에서 사이트의 대상이 바뀌면 그 비밀번호를 보내지 않습니다(playterm 에서 직접 고친 경우는 따라감). 창을 여러 개 띄워도 서로 저장한 비밀번호를 지우지 않습니다 |
| `known_hosts` | SSH 호스트 키. 알려진 호스트의 키가 바뀌면 — 종류가 다른 키여도 — 접속을 거부합니다(중간자 공격 방지). 알고 있는 키 종류를 먼저 요청합니다. OpenSSH의 `~/.ssh/known_hosts`와 시스템 파일(`/etc/ssh/ssh_known_hosts`, Windows는 `%ProgramData%\ssh\ssh_known_hosts`)도 읽기 전용으로 함께 확인하므로, OpenSSH로 이미 신뢰한 서버는 다시 묻지 않습니다. 그 파일들의 `@cert-authority`·`@revoked`도 반영합니다. Windows에서는 파일과 폴더의 소유자가 SYSTEM·Administrators·현재 사용자이고 다른 계정이 쓸 수 없을 때만 읽습니다. 새로 신뢰한 키는 이 파일에만 기록하고 OpenSSH 파일은 고치지 않습니다 |
| `known_rdp_hosts` | RDP 서버 인증서 지문. 바뀌면 접속을 거부합니다 |

## 단축키

| 키 | 동작 |
|---|---|
| Ctrl+Shift+T (또는 Ctrl+Shift+N) | 새 탭 (로컬 명령 프롬프트) |
| Ctrl+Shift+O | 빠른 연결 |
| Ctrl+Shift+R | 닫은 탭 다시 열기 |
| Ctrl+, | 설정 |
| Ctrl+Shift+S | 사이트 관리 |
| Ctrl+Shift+W / 휠 클릭 | 탭 닫기 |
| Ctrl+Shift+D | 탭 복제 |
| Ctrl+Tab / Ctrl+Shift+Tab | 다음 / 이전 탭 |
| Alt+→ / Alt+← | 다음 / 이전 탭 (기본 끔 — 도구 → 설정 → 키보드·클립보드에서 켬) |
| Ctrl+Shift+B | 사이트 목록 표시/숨김 |
| Ctrl+Shift+F | 찾기 (스크롤백 포함) |
| Ctrl+Shift+E | SFTP 탐색기 (옆 패널) 열기/닫기 (Ctrl+Shift+X 와 같음) |
| Ctrl+Shift+X | SFTP 탐색기 (옆 패널) 열기/닫기 |
| Ctrl+Shift+M | 명령 입력창 (하단) 열기/닫기 |
| Ctrl+Shift+I | 모든 탭에 동시 입력 켜기/끄기 |
| 드래그 / 더블클릭 / 트리플클릭 | 문자 / 단어 / 줄 선택 (Shift+클릭으로 확장) |
| Ctrl+클릭 (macOS 는 Cmd+클릭) | 터미널의 http(s) 링크를 브라우저로 열기 (설정에서 끌 수 있음) |
| Shift+드래그 | 마우스를 쓰는 프로그램(vim `mouse=a`, htop, mc, tmux) 안에서도 로컬 선택 |
| Ctrl+C | 선택 영역이 있으면 복사, 없으면 ^C 전송 |
| Ctrl+Shift+C, Ctrl+Insert | 복사 |
| Ctrl+Shift+V, Shift+Insert (Ctrl+V 는 설정에서 켬) | 붙여넣기 |
| (설정) 드래그 선택 / 오른쪽·가운데 클릭 | 선택하면 바로 복사 / 붙여넣기 — 도구 → 설정의 복사 / 붙여넣기 (기본 끔) |
| F11 | 전체 화면 |
| Ctrl+휠, Ctrl+= / Ctrl+- / Ctrl+0 | 글꼴 크게 / 작게 / 기본 크기 (Ctrl+= / - / 0 은 설정에서 끌 수 있음) |

## 개발

```powershell
cargo test --workspace                              # 단위 + SSH 루프백 통합 테스트
cargo run -p playterm-net --example dev_sshd        # 127.0.0.1:2222 테스트 SSH 서버 (tester / secret)
cargo run -p playterm-net --example dev_sshd -- --authorized-keys key.pub --sftp-root C:\temp   # 공개키 인증 / SFTP 루트
cargo run -p playterm -- ssh://tester@127.0.0.1:2222
```

- 화면 흐름 테스트(`crates/playterm/src/ui_tests.rs`, egui_kittest): 앱 전체를 창 없이 띄워 사용자가 하듯 버튼을 라벨로 찾아 누르고 입력합니다
  (빠른 연결 → 텔넷 접속, SSH 호스트 키·비밀번호 확인 → SFTP 탐색기 [다시 시도], 장비의 `rz` → 파일 선택 → ZMODEM 보내기,
  사이트 관리 저장·저장 여부 질문·Esc, 설정 미리보기·취소, 매크로 관리, 동시 입력, 대화상자가 제자리에 있는지).
  파일 선택 창은 `picker` 모듈을 거치므로 테스트에서 가짜 응답으로 바꾸고, SSH 서버는 `playterm-net` 의 `testing` 기능(테스트 빌드에만)을 씁니다.
- 코드는 `cargo fmt --all` 로 정리합니다(설정: `rustfmt.toml`). 포맷만 바꾼 커밋은 `.git-blame-ignore-revs` 에 넣어 두며, 로컬 `git blame` 에서 건너뛰려면
  `git config blame.ignoreRevsFile .git-blame-ignore-revs`.
- PR 과 `master` push 마다 GitHub Actions(`.github/workflows/ci.yml`)가 Windows·macOS 에서 포맷 검사(`cargo fmt --check`), clippy(`-D warnings`)와 전체 테스트를, Linux 에서 `playterm-net` 테스트를 실행합니다.
- ZMODEM 연동 테스트는 lrzsz(`rz`/`sz`)가 없으면 건너뛰지만, `PLAYTERM_REQUIRE_LRZSZ=1` 이면 실패로 처리합니다(CI 의 macOS·Linux 는 lrzsz 를 설치하고 이 값을 켭니다).

## 로드맵

1. ~~워크스페이스 뼈대~~
2. ~~터미널 렌더링 + SSH/Telnet 접속~~
3. ~~세션 관리자(저장, 마스터 비밀번호 볼트) · 탭 개선 · 텍스트 선택/복사~~
4. ~~SSH 키 인증 · Pageant / Windows OpenSSH 에이전트~~
5. ~~SFTP · 포트 포워딩~~
6. ~~시리얼(COM) · 세션 로깅~~
7. ~~원격 데스크톱(RDP) · 탭 도킹 · 템플릿~~

## 라이선스

[MIT](LICENSE)

단, 버튼 아이콘 글꼴 `assets/icons/material-symbols-subset.ttf` (Google 의 Material Symbols Rounded 서브셋)는 MIT 가 아니라
[Apache License 2.0](assets/icons/LICENSE.txt) 을 따릅니다. 앱 안의 **도움말 → 오픈소스 라이선스** 에도 표시됩니다.
