# playterm

[한국어](README.md) | **English** | [日本語](README.ja.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | [Português (Brasil)](README.pt-BR.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [繁體中文](README.zh-TW.md) | [Русский](README.ru.md)

[Report a security vulnerability privately](SECURITY.md)

[Contributing](CONTRIBUTING.md) | [Versioned changes](docs/releases/)

This README describes development on master. See [the v0.9.2 changes](docs/releases/v0.9.2.md)
and [release notes](https://github.com/playok/playterm/releases) for shipped features and update notes.

**One window for every box you manage — SSH, Telnet, serial consoles and Windows Remote Desktop, in tabs.**

playterm is a terminal for Windows, macOS and Linux written in Rust (egui + alacritty_terminal + russh + IronRDP).
It ships as a single portable executable for x64 and ARM64, with no installer and no runtime to install (Linux needs the [system libraries below](#linux)).

![playterm connected over SSH (dark theme)](docs/screenshots/main-dark.png)

## Highlights

- **SSH, Telnet, serial and RDP** side by side in one window
- **Split view**: drag tabs to the edges to see several sessions at once
- **Connect many at once**: Ctrl/Shift+click sites to open them together, or save them as a **template** (tabs, columns, rows or grid) and open it with a double-click
- **SSH extras**: key authentication (OpenSSH / PuTTY `.ppk`, Pageant, Windows OpenSSH agent), `-L` / `-R` / `-D` port forwarding, and an SFTP explorer panel beside the terminal
- **Remote Desktop**: resolution that follows the tab size, sound, Unicode/IME input, and certificate pinning. Clipboard, folder and printer sharing are Windows only
- **Password vault**: saved passwords are encrypted with a key kept in the OS keychain (macOS Keychain, Windows Credential Manager, Linux Secret Service; XChaCha20-Poly1305), so connecting never asks for a master password
- **Site list export/import**: the sites and their saved passwords go to one file, to import on another PC; only that file is encrypted with a master password (Argon2id + XChaCha20-Poly1305)
- **Toolbar address box**: `user@host`, `ssh://…`, `telnet://…` connect at once; a host without a user opens Quick Connect filled in
- **Network-device friendly**: automatic login, typing into several tabs at once, session logging, keep-alive, CP949 (EUC-KR) with encoding auto-detection, and ZMODEM downloads and uploads (`sz`/`rz`)
- **Site manager**: folders, per-site tab colors, PuTTY, Xshell and SecureCRT session import, and a `playterm>` command prompt in unconnected tabs
- Korean / English / Japanese / Simplified Chinese / Spanish / Brazilian Portuguese / German / French / Traditional Chinese / Russian UI, dark / light themes

## Screenshots

The screenshots show the Korean UI; English is one setting away.

| Two servers side by side from a template | The start screen of an unconnected tab |
| --- | --- |
| ![Two SSH sessions opened side by side from a template (light theme)](docs/screenshots/split-light.png) | ![The start screen with recent sites and Quick Connect (light theme)](docs/screenshots/start-light.png) |

## Layout

| Crate | Role |
|---|---|
| `crates/playterm-term` | Terminal emulation (alacritty_terminal), international charset conversion, color palettes |
| `crates/playterm-net` | SSH (russh) / Telnet / serial / RDP (IronRDP) transports, session event and command channels, ZMODEM receiving and sending |
| `crates/playterm-types` | Protocol, forwarding, serial and RDP settings shared by config and transports |
| `crates/playterm-config` | Site list (`sessions.toml`), password vault (`vault.toml`), settings (`settings.toml`) |
| `crates/playterm-i18n` | UI strings for ten languages and translation validation |
| `crates/playterm` | GUI app (eframe/egui): rendering, keyboard/IME input, dialogs, updates |
| `crates/playterm-sign` | Signs release checksums (for release builds) |

## Building

```powershell
cargo build --release
```

- Needs Rust 1.95+ and the MSVC build tools (Visual Studio 2022).
- **On Windows ARM64 you also need clang** (to build the crypto library `ring`):
  `winget install LLVM.LLVM`, then add `C:\Program Files\LLVM\bin` to PATH.

### Setting up Windows for development (new PC)

Run once in PowerShell. The Build Tools need the C++ tools for both ARM64 and x64, so that `release.cmd` can build both architectures.

```powershell
winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.VC.Tools.ARM64 --add Microsoft.VisualStudio.Component.Windows11SDK.26100 --includeRecommended"
winget install LLVM.LLVM
winget install Rustlang.Rustup              # on an ARM64 PC add --architecture arm64 (see below)
# then, in a new terminal
rustup default stable
rustup component add clippy rustfmt
rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc
```

**Notes from Windows ARM64 (Snapdragon and the like)**

- **Git Bash runs under x64 emulation.** Inside it `$PROCESSOR_ARCHITECTURE` says `AMD64`, so the PC looks like an x64 one.
  Check the architecture in PowerShell with `[System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture` (`Arm64`).
- Install the **ARM64 rustup** (`winget install Rustlang.Rustup --architecture arm64`). With the x64 one the compiler runs emulated (slower)
  and the default target is x64. Afterwards `rustc -vV` should say `host: aarch64-pc-windows-msvc`.
- On an ARM64 PC winget installs the ARM64 LLVM (`woa64`). That is fine; the same clang also handles the x64 cross build (`--target x86_64-pc-windows-msvc`).
- The `VCTools` workload alone may leave out the tools for the other architecture, so name `VC.Tools.ARM64` and `VC.Tools.x86.x64` explicitly.
- The PATH changes made by the installers (`%USERPROFILE%\.cargo\bin`, LLVM) apply **only to terminals opened afterwards**. `build.cmd` and
  `release.cmd` add LLVM themselves, but a plain `cargo build` needs LLVM on PATH.
- In PowerShell, run a script in the current folder with its path: `.\build.cmd`.
- An x64 exe built on an ARM64 PC runs there under x64 emulation; that is no substitute for testing on native x64.
- For reference (Snapdragon X2 Elite, first build): ARM64 release about 3 minutes, x64 cross release about 2.5 minutes.

### Scripts (cmd)

| Command | What it does |
|---|---|
| `build.cmd` | Release build → `target\release\playterm.exe` (`build.cmd debug` for a debug build) |
| `release.cmd` | clippy → tests → ARM64 and x64 packages → zips and `SHA256SUMS.txt` in `dist\` (`release.cmd x64` builds one architecture) |

Both scripts put LLVM (clang) on PATH by themselves and build with `--locked`, so only the dependency versions in `Cargo.lock` are used.
`release.cmd` stops when there are uncommitted changes (`release.cmd dirty` makes a test package anyway).

### GitHub releases (automatic build)

Pushing a tag that starts with `v` runs GitHub Actions (`.github/workflows/release.yml`): on Windows clippy → tests → x64 and ARM64 packages,
on macOS tests → arm64 and x64 `playterm.app` DMGs and zips (signed ad hoc). When both succeed, the two DMGs and four zips are uploaded with
`SHA256SUMS.txt`, its signature `SHA256SUMS.txt.sig` and `SHA256SUMS-macos.txt` (for the macOS DMGs and zips) to that tag's release. The tag must match the version in `Cargo.toml`.

Code signing happens only when its repository secrets are set (without them, as before: unsigned / ad hoc); the release notes follow.
- Windows: `WINDOWS_CERT_PFX` (base64 of the .pfx), `WINDOWS_CERT_PASSWORD` → signed with `signtool` (SHA-256, timestamped). By hand: `package.ps1 -CodeSign`.
- macOS: `MACOS_CERT_P12` (base64 of a Developer ID Application .p12), `MACOS_CERT_PASSWORD` → hardened-runtime signature, and with
  `MACOS_NOTARY_APPLE_ID`, `MACOS_NOTARY_TEAM_ID`, `MACOS_NOTARY_PASSWORD` notarized too. The certificate goes into a keychain of the job's own, deleted at its end.

The in-app updater installs only releases with a valid signature, so a tag build needs the signing private key (hex) in the repository secret
`PLAYTERM_SIGNING_KEY`. Make a key with `cargo run -p playterm-sign -- keygen > keyfile` (the public key it prints goes into `PUBLIC_KEY` in
`crates/playterm/src/update.rs`) and store it with `gh secret set PLAYTERM_SIGNING_KEY < keyfile`. Keep the private key safe, outside the repository.
If it is lost, make a new key and release a version with the new `PUBLIC_KEY`; users of earlier versions then have to download that one by hand.

```powershell
git tag v0.1.0
git push origin v0.1.0
```

Running it by hand from the Actions tab (**Release → Run workflow**) makes no release; the same builds are kept as workflow artifacts (`playterm-windows`, `playterm-macos`; to try the build).

### Release packages

```powershell
rustup target add x86_64-pc-windows-msvc     # once
release.cmd                                  # or: pwsh scripts\package.ps1 (packages only, no checks or tests)
```

- The executables in `playterm-<version>-windows-<arch>.zip` are **not compressed (no UPX)**. Packed executables are often flagged or blocked
  by antivirus products, so no `-upx.zip` packages are made any more. Installations of earlier UPX packages get the uncompressed package through the in-app updater.
- The C runtime is linked statically (`.cargo/config.toml`), so no VC++ redistributable is needed.
- DLLs are loaded from System32 only (the `/DEPENDENTLOADFLAG` link option and `SetDefaultDllDirectories` at start): a DLL of the same name
  next to the exe (in Downloads, say) is not used.
- The screen is drawn with OpenGL (glow); where OpenGL is not available (a VM without a GPU, for example) playterm switches to wgpu (DX12) by itself.
  Set `PLAYTERM_RENDERER=wgpu` or `glow` to force one.
- The icon is generated by `assets/make_icon.py` (`playterm.png`, `playterm.ico`, and `playterm.icns` for macOS).
- Button icons are drawn with a subset of Material Symbols Rounded (Apache-2.0) holding only the icons used (`assets/icons/material-symbols-subset.ttf`, about 7 KB).
  After adding an icon to `crates/playterm/src/icon.rs`, run `python assets/make_icon_font.py` (needs fontTools) again; a test reports missing icons.

### macOS (.app)

playterm also builds and runs on macOS (needs Rust 1.95+ and the Xcode command line tools; runs on macOS 11 or later).

```sh
cargo build --release                        # target/release/playterm
scripts/package-macos.sh                     # arm64 and x64 → dist/playterm-<version>-macos-<arch>.dmg and .zip (playterm.app)
scripts/package-macos.sh universal           # one app for Apple silicon and Intel (lipo)
RUSTUP_TOOLCHAIN=1.95 scripts/package-macos.sh arm64   # with a toolchain other than the default
```

- Open the DMG and drag `playterm.app` onto the Applications link (or unzip the zip and move it there). The SHA-256 sums of the DMGs and
  zips go to `dist/SHA256SUMS-macos.txt`. With a Developer ID the DMG is signed too, and notarized and stapled with the notarization secrets.
- The app is **signed ad hoc** by default. Gatekeeper stops such an app downloaded from the internet on its first run: right-click → Open (or
  System Settings → Privacy & Security → Open Anyway). With `MACOS_SIGN_IDENTITY` set to a "Developer ID Application" certificate, the app is
  signed with the hardened runtime and a timestamp. With `MACOS_NOTARY_APPLE_ID`, `MACOS_NOTARY_TEAM_ID` and `MACOS_NOTARY_PASSWORD` (an
  app-specific password) too, it is notarized (`notarytool submit --wait`), the ticket stapled, Gatekeeper's verdict checked and the zip made again.
- The terminal font defaults to Menlo, with Apple SD Gothic Neo for Hangul. The default SSH user is `USER`, and the agent is `SSH_AUTH_SOCK`.
- Installing updates from within the app works on Windows only. On macOS a new version (when its release has a zip for this Mac) is announced
  and its release page opened.

### Linux

Unpack `playterm-<version>-linux-<arch>.tar.gz` (x64 / arm64) from a release and run `playterm`. It needs glibc 2.35 or later (Ubuntu 22.04,
Debian 12, Fedora 36 and later), X11 or Wayland with OpenGL, ALSA, libudev, OpenSSL 3, and `libxkbcommon-x11` with `libxcb-xkb` for the keyboard.
Those two libraries are loaded at run time (`dlopen`), so `ldd` does not list them; minimal installs and VMs without a desktop may lack them.

If playterm exits with `libxkbcommon-x11.so could not be loaded` on Ubuntu/Debian:

```sh
sudo apt install libxkbcommon-x11-0 libxcb-xkb1
```

- playterm does not update itself on Linux (nor announce new versions): download new versions from the releases page.
  Check them with `SHA256SUMS-linux.txt` (`sha256sum -c --ignore-missing SHA256SUMS-linux.txt`).
- To make a package yourself, run `scripts/package-linux.sh` on Linux (build dependencies are in [CONTRIBUTING.md](CONTRIBUTING.md)).
  It makes `dist/playterm-<version>-linux-<arch>.tar.gz` and `dist/SHA256SUMS-linux-<arch>.txt` for the machine's own architecture.

## Running

See the [compatibility matrix](docs/compatibility.md), [stress tests](docs/stress-testing.md), [release process](docs/release-process.md), and [validation results](docs/validation.md).

```powershell
playterm                                  # connection dialog
playterm ssh://user@host:22               # connect right away
playterm --cp949 telnet://192.168.0.1     # older CP949 (EUC-KR) devices
playterm -i ~/.ssh/id_ed25519 ssh://user@host   # key file
playterm -L 8080:db:5432 -D 1080 ssh://user@host   # port forwarding (same syntax as OpenSSH, -R works too)
playterm serial://COM3:115200             # serial console (8N1)
playterm rdp://user@host                  # Windows Remote Desktop
```

## Local command prompt

A tab that is not connected (a new tab with Ctrl+Shift+T, a tab whose connection ended, or when no tab is open) shows a `playterm>` prompt.
Connection commands connect in that tab, and the prompt comes back when the connection ends.

| Command | Does |
|---|---|
| `ssh [-p port] [-l user] [-i key] [-J jumphost] [-X\|-Y] [-L/-R/-D ...] [--cp949] [user@]host[:port]` | SSH (without a user, your user name on this PC). `-J` goes through a jump host: a site name or `user@host:port`; `-X` forwards X11, `-Y` trusted X11 |
| `telnet host [port]` | Telnet |
| `serial COM3 [speed]` | Serial console |
| `rdp [user@]host[:port]` | Remote Desktop |
| `ping [-t] [-n count] [-w ms] [-l size] [-4\|-6] host` | Check that a host answers (the options of Windows' `ping`: 4 times by default, `-t` until Ctrl+C, `-c count` works too). Sent through the Windows ICMP API without administrator rights; at the end it shows the loss and round-trip statistics |
| `open` | Site Manager |
| `open name\|number` | Connect a saved site (the number from `sites`, or part of the name) |
| `sites [search]` | List saved sites |
| `ls [-l] [-a] [path]`, `dir [/a] [path]` | List files (patterns like `*.log` work, `-a`: include hidden files) |
| `cd [path]`, `pwd` | Change folder (`cd` alone goes home, `cd ..`, `cd D:`) / current folder |
| `new` / `quick` | New site / Quick Connect |
| `r` | Reconnect the last connection |
| `clear`, `exit`, `help` | Clear the screen, close the tab, help |

←/→/Home/End edit the line, ↑/↓ recall earlier commands, Ctrl+C cancels the input, Ctrl+L clears the screen.

## Menus and the site manager

- Menu bar: **File · Edit · View · Tools · Tab · Window · Help**. Items with a shortcut show it in the menu.
- **Help → Open-source licenses**: the licenses of playterm (MIT) and of every open-source component built into the executable (searchable, with each one's full license text and source repository).
  The list is generated with `cargo metadata` at build time, so it follows dependency changes by itself.
- **File → Site Manager** (Ctrl+Shift+S): sites by folder (searchable) on the left, the settings of the selected site on the right.
  It is a window that does not cover the app: drag it aside and change settings while reading the terminal (a connection error, say). Esc or × closes it.
  - [New site] / [New folder] / [Duplicate] / [Delete]; [Connect] / [Save] / [Revert] at the bottom right
  - **Folders** can be nested (`prod/web`). Right-click a folder for New site here, New folder inside, Rename and Delete; right-click a site for
    Connect, Duplicate, Move to folder and Delete; right-click the empty space for New site and New folder.
    Renaming a folder takes its sites and subfolders along; deleting a folder deletes no site: what is inside moves up to the parent folder.
  - Drag a site in the tree to arrange it: a line shows where it will go. The site list uses the same order. Folders you have not arranged are sorted by name.
  - Folders have a yellow folder icon, sites a badge with the connection type (SSH green, TEL orange, COM (serial) purple, RDP blue), also in the site list.
  - **[Tree] / [Grid]** switches the view. The grid has one row per site (type, name, target, user, folder); the chosen view is remembered.
  - Moving to another site or closing the window with unsaved changes asks whether to save them.
  - Double-clicking a site connects it and closes the window.
- The site list on the left of the main window (Ctrl+Shift+B) is for quick access. [Manage] or right-click → Edit opens the Site Manager.
- **File → Import → PuTTY sessions**: pick sessions saved by PuTTY (in the registry) and import them as sites.
  Host, port, user, key file, encoding, terminal type, port forwarding and serial settings are carried over; sites that already exist are unchecked by default.
  PuTTY does not store passwords, so none are imported. rlogin/raw sessions are skipped.
- **File → Import → Xshell sessions**: reads the `.xsh` files in Xshell's sessions folder (`Documents\NetSarang Computer\<version>\Xshell\Sessions`,
  or `%APPDATA%\NetSarang\Xshell\Sessions` for Xshell 5) and imports them as sites. Pick **Other folder…** when it is not found or lives elsewhere.
  Xshell's subfolders are kept inside the import folder. Host, port, user, encoding and terminal type of SSH, Telnet and serial sessions are
  carried over; passwords Xshell saved (encrypted), user keys kept inside Xshell and port forwardings are not, and the list says so. Check serial
  settings after the import.
- **File → Import → SecureCRT sessions**: reads the `.ini` files in SecureCRT's sessions folder (`%APPDATA%\VanDyke\Config\Sessions`) and imports
  them as sites. If SecureCRT's configuration folder was moved, pick its `Sessions` folder with **Other folder…**. Subfolders are kept inside the
  import folder. Host, port, user, encoding, terminal type and key file path of SSH2, Telnet and serial sessions are carried over.
  **Passwords SecureCRT saved (encrypted) are not imported**: the import dialog and a notice afterwards say so. Type the password at the first
  connection and choose 'Save password' to keep it in the vault. Port forwardings, firewall (proxy) settings and SecureCRT's global public key
  are not carried over either, and the list says so.
- **Tab color**: give each site a color (red, orange, yellow, green, teal, blue, purple, pink, gray) under "Tab color" in the Site Manager. Its tabs
  are tinted (a bar at the bottom and a light background) and the site list shows the color too — handy for marking production servers red, say.
  An open tab can be recolored by itself: right-click the tab → **Tab color** (or Tab menu → Tab color).
- **Open in new window**: right-click a tab (or the Tab menu) → Open in new window. Moves the tab into a new window in the same process, keeping its connection and session state. The tab leaves its original window.
  Windows share the site list and vault. Detaching a tab does not isolate passwords or create a security boundary.
  File → **New window** opens an empty window (local prompt).
- **Docking (split view)**: drag a tab onto the left, right, top or bottom edge of another tab group to split the view and see several sessions together.
  Drop it in a tab strip to make it a tab of that group. Drag the border between panes to resize them; the pane you click becomes the current tab
  (blue outline). Closing the last tab of a group removes that pane, and new tabs open in the group of the current tab.
- **Connect several sites at once**: Ctrl+click (add/remove one) or Shift+click (a range) sites in the site list, and a bar under the list shows
  `N selected [Connect] [Side by side ▾] [Save template]` (also in the right-click menu of the selected sites).
  [Connect] opens them as tabs; [Side by side] splits the view into columns, rows or a grid. Saved passwords are used without asking.
- **Templates**: save a group of sites you often open together under a name (select them, then [Save template]). Choose the name, the layout
  (tabs / columns / rows / grid) and the sites and their order; double-click the template under **Templates** at the top of the site list
  (or right-click → Connect all) to open them all. Right-click → Edit / Delete. Templates are stored in `sessions.toml`; deleting a site removes it from its templates.

## Display and search

- **Tools → Settings**: language (system / 한국어 / English / 日本語 / 简体中文 / Español / Português (Brasil) / Deutsch / Français / 繁體中文 / Русский), UI theme (follow the system (default) / dark / light), font, size, color theme, scrollback lines. Changes preview
  in the open tabs right away, and [Cancel] puts them back.
  - Font: any font installed on this PC (system and per-user, monospaced fonts first, searchable) or a TTF/OTF/TTC file via [From file…].
    Hangul missing from the font is drawn with Malgun Gothic.
  - Color themes: Campbell, One Half Dark/Light, Solarized Dark/Light, Tango Dark, Dracula, Gruvbox Dark
  - Connection timeout (default 15 s, 3–300 s): gives up when an SSH, Telnet or RDP server does not answer for that long. It covers everything
    from the TCP connect to the finished login (the SSH handshake and authentication, RDP's TLS and logon), not counting time spent confirming a
    host key or typing a password. Applies to new connections.
  - Copy / paste: the keys the terminal uses.
    - Copy: **copy on select** (as in PuTTY, off by default) · Ctrl+C (only with a selection, ^C otherwise) · Ctrl+Shift+C · Ctrl+Insert
    - Paste: Ctrl+Shift+V · Shift+Insert · Ctrl+V (off by default) · **right click** (as in PuTTY, off by default — then Ctrl+right click opens the menu) · **middle click** (off by default)
    - Keys turned off go to the remote side as they are (with Ctrl+V off, vim and others get ^V). Menus and the shortcut list show the keys that are on.
    - Dialogs and text fields always take Ctrl+C/V/X, Ctrl/Shift+Insert and Shift+Delete, whatever the setting.
    - Remote copy (OSC 52, on by default): remote programs such as tmux or vim can put text on this PC's clipboard, only from the tab on screen,
      up to 1 MB, with a notice each time. Reading the clipboard from the remote side is always refused.
    - Programs that use bracketed paste get pasted text without any ESC in it, so a paste cannot end early and run as typed commands.
    - Confirm paste (on by default): pasting several lines where there is no bracketed paste would run each line as a command, so the text is shown first
      for confirmation.
    - Copying in the terminal slides up a short notice at the bottom, like `Copied · 104 chars · 3 lines “pla…~>”`: the size and the first
      and last 3 characters (line breaks shown as ⏎, tabs as →), so copying the wrong range is noticed right away.
- **Status bar** (bottom of the window, View → Status bar): connection state, target, encoding, logging indicator,
  terminal size (columns×rows), data received/sent on this connection (↓/↑, bytes after decryption), Caps Lock and Num Lock.
- **Cursor shape and color** (Tools → Settings → Terminal): a block (the default), box, underline, middle line, vertical bar or X mark, in the theme's color
  or one of your own. A shape (DECSCUSR) or color (OSC 12) a program asks for is used instead; the shape is yours again once a full-screen program quits or
  the connection ends.
- **Blinking cursor** (Tools → Settings → Terminal, on by default): the cursor stays visible while you type and stops blinking when another window has
  the focus. Programs that ask for a steady or blinking cursor (DECSCUSR, as vim can) get it; with the setting off it never blinks.
- **Open links** (Tools → Settings → Terminal, on by default): **Ctrl+click** (Cmd+click on macOS) opens an `http://` or `https://` address in the
  terminal in the default browser. Hold the key and point at it to see it underlined, with a hand cursor and the address. Addresses wrapped onto the
  next row are read whole, a trailing period, comma or closing bracket is left out, and OSC 8 hyperlinks (`ls --hyperlink`, …) open too.
  Other kinds (`file:`, `javascript:`, …) never open. Inside programs that use the mouse (vim `mouse=a`, tmux), Ctrl+click on a link still opens it.
- Font size: **Ctrl+wheel**, **Ctrl+= / Ctrl+- / Ctrl+0** (also in the View menu). The size is saved.
- **Find (Ctrl+Shift+F)**: searches the screen and the scrollback. Enter goes up (older output), Shift+Enter down.
  Visible matches are yellow and the current one is selected, ready to copy. All-lowercase searches ignore case.

## Automatic login

Under **Automatic login** in the Site Manager, set "prompt → input" steps, and playterm types the input when that prompt appears after connecting.
Use it for logins on Telnet devices and serial consoles, or for commands after an SSH login (`sudo -i` and so on).

| Wait for | Send |
|---|---|
| `login:` (or `Username:`) | `{user}` |
| `Password:` | `{password}` |

- When a line on the screen **ends with** the text to wait for, the input is typed followed by Enter (case is ignored). Lines like "Last login: ..." do not match.
- `{user}` becomes the site's user name and `{password}` the password saved in the vault (Telnet and serial sites can store a user name and password too).
- Steps run once each, in order; the next step is checked after a new line arrives. Typing yourself (other than just Enter) stops the automatic login.
- It stops when the next prompt does not come within a minute, so a `Password:` showing up much later (another program's output) never gets the password.
- If no password is saved, it stops at that step and tells you.

## Typing into all tabs

For sending the same commands to several devices. Toggle it with **Ctrl+Shift+I** (or Tab menu → Type into all tabs).

- While it is on, the keys and pastes in the current tab **go to the other connected tabs too**, sent with each tab's encoding and cursor-key mode.
- The tab bar shows an orange `Typing into all tabs · N other` with [Turn off], and the tabs that receive the input have orange titles.
- To leave a tab out, right-click it and uncheck **Include in simultaneous input**. Unconnected tabs (the local prompt) receive nothing.

## Command input bar

A box under the terminal to write commands before sending them. Toggle it with View → **Command input bar** or **Ctrl+Shift+M** (remembered for the next run).

- **Enter** sends, **Shift+Enter** starts a new line. Several lines are typed one by one, each with Enter. Enter on an empty box sends just Enter.
- **↑ / ↓** bring back what you sent before.
- Send to: **This tab** (and the other tabs when typing into all tabs is on) or **All tabs** (every connected tab, except tabs with 'Include in simultaneous input' unchecked).

## Keep-alive and sleep prevention

So long-running sessions are not dropped, set a **keep-alive** for each site (Site Manager → Keep-alive). It is only sent when nothing has been sent for that long.

| Mode | Sends | Prevents |
|---|---|---|
| Protocol keep-alive (default, 60 s) | SSH keepalive request, Telnet `IAC NOP` | Idle disconnects by firewalls, routers and servers; also notices SSH connections that stopped answering |
| Type text | The text, as if typed (default `\x20\b` = space + backspace) | Idle logouts on devices and shells (Cisco `exec-timeout`, `TMOUT`) |
| Off | Nothing | |

- The text can use `\r` (Enter), `\n`, `\t`, `\b` (backspace), `\e` (Esc), `\\` and `\xHH`. Space + backspace leaves a half-typed command alone, but in a pager such as `--More--` the space turns the page.
- Serial has no protocol keep-alive, so use typed text there.

**Prevent sleep** (Settings → Prevent sleep): while a session is connected, Windows does not go to sleep from idleness and drop the connection.
The default is "No sleep while connected"; you can also pick "Keep the screen on while connected" or "Off". While it is active the status bar shows `No sleep`.
Closing the lid or choosing Sleep yourself still puts the PC to sleep.
While a laptop's lid is closed and no external display is in use, this and the screen saver prevention below are paused; they resume when the lid is opened.

**Prevent screen saver** (Tools menu, remembered for the next run): keeps the screen saver from starting, connected or not.
The sleep-prevention signal cannot stop the screen saver, so when the PC has had no input for over 30 seconds playterm sends a zero-distance
mouse move to reset the idle time. That also postpones idle screen-off and automatic locking. While it is active the status bar shows `No screen saver`.

## Encoding auto-detection

With a site's encoding set to **Auto-detect** (the default for new sites), playterm decides from the output whether it is UTF-8 or CP949.
A couple of Hangul characters settle it; if it is CP949, output that was garbled before is redrawn (the prompt lines from before the connection keep only their text).
The status bar shows something like `CP949 (EUC-KR) (auto-detected)`. Selecting an encoding explicitly turns detection off.

Shift_JIS, EUC-JP, GBK, GB18030, Big5, Windows code pages and ISO-8859 encodings are also available per site.
The UI follows the OS language by default, falling back to English for unsupported locales. An explicit language choice survives restart.
See [language and encoding support](docs/i18n.md).

## Serial and logging

- In the connection dialog, protocol **Serial** → COM port (from the list or typed), speed, data bits, parity, stop bits, flow control.
- Right-click a tab → **Send BREAK** (serial: a 300 ms line break, Telnet: `IAC BRK`) — for entering ROMMON or password recovery on devices.
- Session logs: turn on automatic logging under "Session log" in the Site Manager, or start/stop it by hand from the Log menu of a tab (right-click).
  - Text: the output without control characters and color codes (UTF-8, optionally with a timestamp on every line)
  - Raw: the bytes exactly as received
  - Default folder: `Documents\playterm-logs`, file name: `SessionName_YYYYMMDD_HHMMSS.log`

Session logs append to unencrypted files without automatic rotation or retention limits. Output may contain passwords, tokens or other sensitive information; manage file access, retention and deletion accordingly.

## SFTP and port forwarding

- **SFTP explorer (side panel)**: Tools → SFTP explorer, [SFTP] in the tab bar, or **Ctrl+Shift+X** (Ctrl+Shift+E works too). A panel slides out from the right of the window, beside the terminal, and shows
  the remote files of the current tab (it follows when you switch tabs).
  Upload / upload folder / download / new folder / delete buttons, double-click to open a folder or download a file, drag files in from Explorer to upload.
  Drag the left edge of the panel to change its width.
- Downloads go to a partial file next to the target (`.name.….part`) that replaces it once complete, so a failed or cancelled download leaves an
  existing file as it was. Names from the server that cannot be used on this PC or could point outside the folder (`..`, `\`, `:`, device names
  such as `CON`, ...) are refused with a message.
- The SFTP explorer opens at the **current directory of the terminal's shell**; **[Terminal's folder]** goes back there any time.
  playterm opens another, invisible channel on the same SSH connection and reads the shell process's directory (`/proc/<shell>/cwd`): no shell
  setup is needed and nothing is typed into the terminal. Nested shells (`bash` in `bash`) are followed. It works on Linux servers; when the
  directory cannot be found (another OS, a shell of another user after `sudo`, ...) SFTP opens at the login directory.
- When a download finishes, the transfer list shows **[Open folder]**, which opens Windows Explorer (macOS: Finder) with the file selected.
- Icons tell files apart: folders are yellow folders, files get a colored band by kind (images green, archives purple, code blue, scripts orange,
  configuration teal, documents red, media pink, executables dark red; text and others striped).
  Symbolic links get a small arrow, and hidden files (starting with .) are dimmed.
  Change folders, upload (files/folders, or drop them on the panel), download (folders as a whole), new folder, rename, delete, transfer progress/cancel.
- **Selecting several**: Ctrl+click (add/remove one), Shift+click (a range), Ctrl+A or the checkbox at the top of the list (all). [Download (N)],
  [Delete (N)] and 'Download/Delete N selected' in the right-click menu act on all of them; downloading several asks for one folder to put them in.
  After a click in the list, Delete deletes the selection (after asking) and Esc clears it.
- Port forwarding is set under "Port forwarding" in the Site Manager and starts on connecting.
  - Local (L): a port on this PC → connected from the server to the target
  - Remote (R): a port on the server → connected from this PC to the target
  - Dynamic (D): a SOCKS5 proxy on this PC

## Macros

**Tools → Macros**, or **Macros** in the command input bar (Ctrl+Shift+M), runs a named sequence of commands in the current tab, and with
simultaneous input on in the tabs that receive it (from the command bar: in the tabs it sends to).
**Manage macros…** creates and edits them.

```text
# a comment
terminal length 0     ← each line is typed with Enter
@wait #               ← wait until '#' comes in the output (ignoring case)
show running-config
@timeout 60           ← seconds the next @wait steps wait (default 30); past it the macro stops and says so
@sleep 1.5            ← pause (seconds)
@send y               ← type without Enter,  @enter ← Enter alone,  @@… ← a line that starts with '@'
@if down              ← if 'down' came in the output since the last line typed (@ifnot: did not), up to @else / @end
no shutdown
@else
@fail already up      ← end here as failed, saying so (@stop: just end)
@end
enable
@wait Password:
{password}            ← the tab's password ({user}: its user): saved in the vault or typed when connecting
```

- A running macro is shown in the terminal; a key press or **Tools → Macros → Stop the running macro** stops it.
- The **Macro after connecting** of a site runs once it is connected and the automatic login is done (again on reconnecting).
- Macros are kept as they are in the settings file (`settings.toml`): write `{password}` instead of a password.

## ZMODEM downloads (sz)

- Running `sz file...` on the server is recognized by the terminal, and the files are received on this PC. Works over SSH, Telnet and serial (the server needs lrzsz).
- They are saved in **Tools → Settings → ZMODEM downloads** (Windows' Downloads folder by default). A file with the same name is not replaced: the new one is saved as `name (1).ext`.
- With **Ask for the folder each time** (on by default), a window asks where to save when a download starts (starting at the folder picked last).
  `sz` gives up after about 20 seconds without an answer, so the files are received into a temporary folder meanwhile and moved to the chosen one when both are done. Cancelling the window cancels the download and deletes what was received.
- While receiving, the terminal shows the progress of each file, and at the end the files received and where they are. **Ctrl+C** (or Esc, Ctrl+X) cancels.
  After a cancel, the transfer data the server had already sent is dropped instead of filling the screen; only the shell prompt after it is shown.
- Every data block is checked (16/32-bit CRC); a damaged part is received again from where it went wrong, and only complete files are kept (a file is written under a temporary name and renamed at the end).
  Cancelling or losing the connection deletes the file being received. File names from the server lose their path and characters Windows does not allow, so nothing is saved outside the folder.
- ZCOMMAND, a server asking to run a command on this PC, is refused.

## ZMODEM uploads (rz)

- Run `rz` on the server and a window asks for the files to send (several can be picked); closing it cancels. Use it to put files on devices without SFTP (network gear over Telnet or serial, embedded boards).
- Each file shows its progress; **Ctrl+C** (or Ctrl+X, Esc) cancels. Files the server skips (e.g. one of that name exists) are marked.
- When the server already has part of a file (`rz -r`), the rest is sent; after an error, sending goes on from where the server asks.

## Remote Desktop (RDP)

Connects to a Windows Remote Desktop server and draws its screen inside a tab (playterm connects itself; it does not start mstsc).
Choose protocol **RDP** in the Site Manager, type `rdp [user@]host[:port]` at the prompt, or run `playterm rdp://user@host`.

- Connection: TCP → TLS → **NLA (CredSSP/NTLM)**. The user is `user` or `DOMAIN\user`. A missing or wrong password is asked for (up to 3 times), and
  'Save password' in the password dialog stores it in the vault.
- **Server certificate**: RDP servers usually have self-signed certificates, so, like an SSH host key, the first connection shows the fingerprint (SHA-256)
  and remembers it in `known_rdp_hosts` once you trust it. If the certificate changes later, the connection is refused.
- **Screen size**: by default it fits the tab — when the window, the site list or the SFTP panel changes the tab's size, the remote resolution follows
  (on servers that support the display control channel). A fixed size like 1920×1080 can be chosen too; if it is bigger than the tab it is scaled down, keeping its proportions.
- **Keyboard**: characters (including Korean IME input) are sent as Unicode, so they arrive as typed whatever the remote keyboard layout; Enter, arrows,
  F1–F12 and Ctrl/Alt combinations are sent as keys (scan codes). playterm shortcuts (Ctrl+Shift+…, Ctrl+Tab, Alt+←/→, F11) are not sent to the remote side.
- **Mouse**: movement, left/right/middle buttons, wheel. The remote cursor is drawn on the screen.
- **Shared clipboard (Windows only)** (site setting, on by default): the Windows clipboard and the remote clipboard are kept in step, so copy and paste work both ways.
- Text sent from the command input bar or by typing into all tabs reaches RDP tabs too.
- **Sound** (site setting, on by default): the remote computer's sound plays on this PC's default output (mstsc's "Play on this computer"). Off, the server is told not to send it.
- **Shared folder (Windows only)** (site setting): the chosen folder shows up as a drive in "This PC" of the remote desktop (mstsc's "Local Resources → Drives"). With **Read-only** on, the remote side cannot change or delete files. Only the folder itself is reachable: `..`, device paths, and links or junctions pointing outside it are never opened. A folder that is missing (an unplugged USB drive, say) is left out and the desktop connects without it.
- **Printer (Windows only)** (site setting, off by default): print from the remote desktop on this PC's default printer. The printer appears only if the remote computer has a driver of the same name (no Easy Print yet).
- **RD Gateway** (site setting): connect through a company RD Gateway (HTTPS, 443 by default), given as `gateway.example.com` or `gateway.example.com:8443`. With the gateway user left blank it logs on with the site's user and password; with one filled in, that account's password is asked when connecting. The gateway's certificate must be one Windows trusts (as with mstsc; self-signed ones are refused). The remote desktop's own certificate is still pinned in `known_rdp_hosts`. When the gateway's policy forbids clipboard, folder or printer sharing, those are turned off with a notice. A gateway consent message is accepted without being shown.
- Not supported yet: microphone input, Kerberos (domain accounts authenticate with NTLM).

Test RDP server: `tools\dev-rdpd` (`cargo run --release` → 127.0.0.1:3389, tester / secret). It draws crosshairs that follow the mouse and prints the keyboard and mouse input it receives.

## Jump hosts (ProxyJump)

Put a saved site's name or `user@host:port` in a site's **Jump host** (quick connect: under Advanced) and playterm first connects to that
server (a bastion) over SSH, then reaches the target through a channel of that connection (as OpenSSH's `ProxyJump` / `-J`). At the local
prompt: `ssh -J bastion db01`.
- With a site's name, that site's key, saved password (while the vault is open) and its own jump host are used (A → B → target, up to 4 hops).
- In `user@host:port`, a missing user is the target site's, a missing port is 22. Login uses the agent and default keys, else a prompt.
- The host keys of the jump host and of the target are each checked against known_hosts.

## X11 forwarding

Turn on **X11 forwarding** in an SSH site's settings (advanced), or connect with `ssh -X host` at the local prompt, and X programs run on the
server (xterm, installers…) show on the X server of this PC.
- On Windows, set `PLAYTERM_XAUTH` to the absolute path of a trusted `xauth.exe` to read or generate cookies. The working directory and PATH are not searched. macOS/Linux also accept an absolute path through this variable.
- An X server must be running here: VcXsrv or Xming on Windows (by default `localhost:0.0`), XQuartz on macOS. Without one, a notice says so.
- Where they show is the site's DISPLAY field (empty: this PC's `DISPLAY`, else `localhost:0.0`).
- The server gets a made-up cookie, and only connections carrying it reach the X server (only this session's programs).
- By default (`-X`) access is **untrusted**: `xauth` makes a limited cookie, so the server's programs cannot read other windows or the
  keyboard. When none can be made (no `xauth`, or an X server without the SECURITY extension, as VcXsrv and Xming usually are), X
  connections are refused, with a notice.
- **Trusted (-Y)** in the site's settings (or `ssh -Y`) passes the real cookie (or none), and the server's X programs can reach the whole
  display of this PC, keyboard included. Turn it on only for servers you trust.

**Post-quantum key exchange:** SSH key exchange offers the ML-KEM hybrids first: `mlkem768x25519-sha256` (X25519MLKEM768, OpenSSH 10's default), then `mlkem768nistp256-sha256` and `mlkem1024nistp384-sha384`. Servers without them get `curve25519-sha256` and the other classical exchanges. Nothing needs to be set, and jump hosts work the same way. `sntrup761x25519-sha512` is not supported.

Turn on **Legacy SSH equipment compatibility** in a site's advanced settings to allow `diffie-hellman-group14-sha1`, `diffie-hellman-group1-sha1`, AES-CBC and HMAC-SHA1 for that site. It is off by default and modern algorithms remain preferred. Enable only for older equipment that needs it. 3DES is not supported. A jump host needs its own saved-site opt-in.

## SSH authentication order

In a site's advanced settings, **User certificate** selects an OpenSSH user certificate (`*-cert.pub`) signed with the matching private key file or agent identity. Leave it blank to discover the private-key path plus `-cert.pub`. Certificates listed by the agent precede bare keys. The SSH server validates the CA, principals, validity and permissions.

An unreadable or malformed explicit certificate causes a connection error. Rejection of an explicit certificate does not retry that key as a bare identity. Automatically discovered or agent-listed certificates may fall back to bare keys. Additional authentication such as OTP remains supported, as does the local RSA private-key signing restriction.

**SSH agent forwarding (-A)** is off by default. Enabling it lets the remote server request authentication signatures from this PC's agent: use it only for trusted sites. It is independent of agent login and applies only to the interactive destination, never to jump hosts. Windows uses the named pipe in `SSH_AUTH_SOCK`, or the OpenSSH agent and Pageant; Unix uses `SSH_AUTH_SOCK`. The endpoint is selected per connection and relay connections are released when the SSH session ends. An unavailable agent or server refusal causes a connection error.

At the local prompt, `ssh -A user@host` enables agent forwarding and `-a` disables it. Select a user certificate in site settings, or place the `-cert.pub` file alongside the private key passed with `-i`.

Native GSSAPI/Kerberos, PKCS#11 and FIDO2 integration is not yet implemented. Device compatibility through an external agent needs validation with that agent and actual hardware (#247).

SSH host certificates require an explicitly trusted CA in `known_hosts`. See [configuration and validation](docs/ssh-host-certificates.md) for CA scope, validity, hostname and revocation checks. Manage stored SSH keys and RDP fingerprints from Tools → Remembered host keys and certificates.

1. The key file set for the session (OpenSSH format / PuTTY `.ppk`). If it has a passphrase, the saved site password is tried first and the passphrase is asked only if the server refuses it
2. SSH agent — `SSH_AUTH_SOCK` if it is a named pipe, otherwise the Windows OpenSSH agent (`\\.\pipe\openssh-ssh-agent`), then Pageant (on macOS, the `SSH_AUTH_SOCK` socket)
3. The default key files `~/.ssh/id_ed25519`, `id_ecdsa`, `id_rsa` (if present)
4. The saved password
5. keyboard-interactive / password prompt

When a public key was accepted and the server still asks for the plain `password` method (for example `AuthenticationMethods publickey,password`), the saved account password is used instead of prompting again. A further factor asked through keyboard-interactive, such as a one-time code, never gets the saved password.

RSA private-key files (including `id_rsa`) sign like any other key, with the `rsa-sha2-512`/`rsa-sha2-256` hash the server advertises. Signing uses `rsa 0.10.0`, the release that patches RUSTSEC-2023-0071. Versions v0.7.0–v0.8.8 refused to sign with RSA key files; the [RSA record](docs/security-rsa-223.md) explains why.

Password fields (login, key passphrase, export master password, a site's password) switch the input method (IME) off: even right after typing
Korean in the terminal, a password is typed in Latin letters instead of jamo hidden behind the dots, which would fail the login. The input mode comes back when the dialog closes.

If you entered the wrong user name, fix it in the **User** field of the password dialog. SSH servers do not allow changing the user during authentication,
so playterm reconnects and logs in as that user; for a saved site, check **Save it in the site too** to change the site's user name as well.

Check **Save password** in the password dialog (for a saved site) to store the password in the vault after a successful login and switch the site to
'Save password'. A wrong password is never stored.
A further factor asked after the password (a one-time code, say) never gets the saved password and is never saved as the password.

The key of the saved passwords is kept in the OS keychain (on Linux without one, in a 0600 file in the settings folder), so connecting and reconnecting
never ask for a master password. A vault made by an older version with a master password asks for it once, then is re-encrypted with a keychain key
and never asks again. Resetting it there with 'Forgot the master password?' keeps the old file as `vault.toml.bak`.

**File → Export sites…** writes the site list with the saved passwords to one `.ptsites` file, encrypted with a master password (8+ characters) chosen then.
**File → Import → Exported playterm sites…** reads it back with the same master password: pick the sites, and their passwords go into this PC's vault.
Sites that already exist (same address) start unchecked.

## Updates

At start-up playterm looks up the latest release on GitHub and tells you about a new version (turn it off in **Tools → Settings → Updates**;
**Help → Check for updates** checks at any time). **Update** downloads the zip for this PC (x64 / ARM64), compares it with the release's
`SHA256SUMS.txt` and replaces `playterm.exe` only if that file's Ed25519 signature matches the public key built into the app. Only versions newer than
the running one are installed (the version is part of the signed file name). The running exe is moved aside to `playterm.exe.old`, deleted at the next
start, and the new version takes effect when playterm restarts (**Restart now**, or later). After **Later**, **⬆ New version** at the right of the
menu bar opens the dialog again; **Skip this version** stops offering that version. An exe in a folder without write access (such as
`Program Files`) cannot be updated: download the new version from the releases page.
On macOS playterm does not replace the signed `playterm.app` itself: **Open the download page** opens the release page.
On Linux playterm does not look for new versions: download them from the [releases page](https://github.com/playok/playterm/releases).

## Configuration files

`%APPDATA%\playterm\config\` (change it with the `PLAYTERM_CONFIG_DIR` environment variable — for portable use)

| File | Contents |
|---|---|
| `sessions.toml` | Saved sites and templates (no passwords) |
| `settings.toml` | Language, UI theme, font, size, color theme, scrollback, opening links, status bar, command input bar, sleep prevention, screen saver prevention, connection timeout, copy / paste keys, site manager view (tree/grid), ZMODEM download folder and asking for it, macros, update check / skipped version |
| `vault.toml` | Saved passwords, encrypted (XChaCha20-Poly1305) with a random key kept in the OS keychain (a master-password vault of an older version is converted once). Each password is stored with the target it was saved for (protocol, user, host, port), also encrypted: if a site in `sessions.toml` is pointed elsewhere, its password is not sent (changes made in playterm carry it along). Several windows do not delete each other's saved passwords |
| `known_hosts` | SSH host keys. If a known host's key changes — even to a key of another type — the connection is refused (protection against man-in-the-middle attacks). Key types on record are asked for first. OpenSSH's `~/.ssh/known_hosts` and the system file (`/etc/ssh/ssh_known_hosts`, on Windows `%ProgramData%\ssh\ssh_known_hosts`) are checked too, read only, so a server already trusted with OpenSSH is not asked about again; their `@cert-authority` and `@revoked` lines apply as well. On Windows they are read only when the file and its folder are owned by SYSTEM, Administrators or the current user and no other account can write to them. Newly trusted keys are recorded only in this file; OpenSSH's files are never changed |
| `known_rdp_hosts` | RDP server certificate fingerprints. A changed certificate is refused |

## Keyboard shortcuts

| Keys | Action |
|---|---|
| Ctrl+Shift+T (or Ctrl+Shift+N) | New tab (local command prompt) |
| Ctrl+Shift+O | Quick Connect |
| Ctrl+Shift+R | Reopen closed tab |
| Ctrl+, | Settings |
| Ctrl+Shift+S | Site Manager |
| Ctrl+Shift+W / middle click | Close tab |
| Ctrl+Shift+D | Duplicate tab |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab |
| Alt+→ / Alt+← | Next / previous tab (off by default — turn on in Tools → Settings → Keyboard & clipboard) |
| Ctrl+Shift+B | Show/hide the site list |
| Ctrl+Shift+F | Find (including scrollback) |
| Ctrl+Shift+E | SFTP explorer (side panel) on/off (same as Ctrl+Shift+X) |
| Ctrl+Shift+X | SFTP explorer (side panel) on/off |
| Ctrl+Shift+M | Command input bar (bottom) on/off |
| Ctrl+Shift+I | Typing into all tabs on/off |
| Drag / double-click / triple-click | Select characters / words / lines (Shift+click extends) |
| Ctrl+click (Cmd+click on macOS) | Open an http(s) link in the terminal in the browser (can be turned off in the settings) |
| Shift+drag | Local selection even inside programs that use the mouse (vim `mouse=a`, htop, mc, tmux) |
| Ctrl+C | Copy if there is a selection, otherwise send ^C |
| Ctrl+Shift+C, Ctrl+Insert | Copy |
| Ctrl+Shift+V, Shift+Insert (Ctrl+V when turned on in the settings) | Paste |
| (setting) drag to select / right or middle click | Copy on select / paste — Copy / paste in Tools → Settings (off by default) |
| F11 | Full screen |
| Ctrl+wheel, Ctrl+= / Ctrl+- / Ctrl+0 | Font larger / smaller / default size |

## Development

```powershell
cargo test --workspace                              # unit + SSH loopback integration tests
cargo run -p playterm-net --example dev_sshd        # test SSH server on 127.0.0.1:2222 (tester / secret)
cargo run -p playterm-net --example dev_sshd -- --authorized-keys key.pub --sftp-root C:\temp   # public-key auth / SFTP root
cargo run -p playterm -- ssh://tester@127.0.0.1:2222
```

- Screen-flow tests (`crates/playterm/src/ui_tests.rs`, egui_kittest) run the whole app without a window and drive it as a user would, finding
  buttons by their labels (Quick Connect → Telnet, the site manager's save / unsaved-changes question / Escape, settings preview and Cancel,
  macros, simultaneous input, dialogs staying in place, SSH host key and password → the SFTP explorer's Try again, a device's `rz` → file picker →
  ZMODEM upload). File pickers go through the `picker` module, answered by the tests; the SSH server is `playterm-net`'s `testing` feature
  (test builds only).
- Code is formatted with `cargo fmt --all` (settings: `rustfmt.toml`). Commits that only reformat are listed in `.git-blame-ignore-revs`; to skip them
  in a local `git blame`: `git config blame.ignoreRevsFile .git-blame-ignore-revs`.
- Every pull request and push to `master` runs GitHub Actions (`.github/workflows/ci.yml`): a format check (`cargo fmt --check`), clippy (`-D warnings`) and all tests on Windows and
  macOS, the `playterm-net` tests on Linux.
- The ZMODEM interop tests skip without lrzsz (`rz`/`sz`), but fail with `PLAYTERM_REQUIRE_LRZSZ=1` (CI installs lrzsz and sets it on macOS and Linux).

## License

[MIT](LICENSE)

Except the button icon font `assets/icons/material-symbols-subset.ttf` (a subset of Google's Material Symbols Rounded), which is under the
[Apache License 2.0](assets/icons/LICENSE.txt), not MIT. It is also listed under **Help → Open-source licenses** in the app.
