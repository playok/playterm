//! Screen flows of the whole app, driven as a user would through egui_kittest: widgets found by
//! their labels (as screen readers see them), clicked and typed into, and the app's state
//! checked after each step.
//!
//! OS dialogs (file pickers) are not driven here; the flows that need one are left out.

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::{Harness, Node};

use crate::app::{MAIN_WINDOW, PlaytermApp};
use crate::menu::Command;
use crate::session::SessionState;

type App = Harness<'static, PlaytermApp>;

/// The app with its own settings folder (Korean, no update check).
fn app(dir: &Path) -> App {
    std::fs::write(dir.join("settings.toml"), "check_updates = false\nlanguage = \"ko\"\n").unwrap();
    app_from_config(dir)
}

fn app_from_config(dir: &Path) -> App {
    let dir = dir.to_owned();
    // The window's fonts come from the system through eframe, which the harness does not run:
    // Hangul is drawn as boxes here (widgets are found by their labels, not pixels).
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .allow_missing_glyphs()
        .build_eframe(move |cc| PlaytermApp::new_in(cc, Vec::new(), &dir).expect("the app starts"));
    harness.run_steps(4);
    harness
}

/// A widget's text as a user reads it: its label without the icon in front (icons are drawn
/// from the private-use area of the icon font).
fn label(node: &Node<'_>) -> String {
    let label = node.accesskit_node().label().unwrap_or_default();
    match label.chars().next() {
        Some(c) if ('\u{E000}'..='\u{F8FF}').contains(&c) => label[c.len_utf8()..].trim_start().to_owned(),
        _ => label,
    }
}

/// A button whose text is `text` (after its icon, if it has one).
fn button<'t>(harness: &'t App, text: &str) -> Node<'t> {
    harness.query_all_by_role(Role::Button).find(|n| label(n) == text).unwrap_or_else(|| panic!("no button {text:?}"))
}

fn has_button(harness: &App, text: &str) -> bool {
    harness.query_all_by_role(Role::Button).any(|n| label(&n) == text)
}

/// Opens menu `menu` and clicks its item `item` (menu items end with their shortcut, which
/// differs between Windows and macOS).
fn menu(harness: &mut App, menu: &str, item: &str) {
    click(harness, menu);
    menu_item(harness, item);
}

/// Clicks item `item` of the open menu (or submenu).
fn menu_item(harness: &mut App, item: &str) {
    harness
        .query_all_by_role(Role::Button)
        // A check item reads "✔ item" when on, "   item" when off.
        .find(|n| label(n).trim_start_matches(['✔', ' ']).starts_with(item))
        .unwrap_or_else(|| {
            let all: Vec<String> = harness.query_all_by_role(Role::Button).map(|n| format!("{:?}", n.accesskit_node().label())).collect();
            panic!("no menu item {item:?}: {all:?}")
        })
        .click();
    harness.run_steps(3);
}

/// Clicks, then lets the app draw a few frames.
fn click(harness: &mut App, text: &str) {
    button(harness, text).click();
    harness.run_steps(3);
}

/// Replaces the text of a text field.
fn type_into(harness: &App, node: &Node<'_>, text: &str) {
    node.focus();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    node.type_text(text);
}

/// A click at a point of the window (not on a widget found by label).
fn click_at(harness: &mut App, pos: egui::Pos2) {
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
    }
    harness.run_steps(3);
}

fn press(harness: &mut App, key: egui::Key) {
    harness.key_press(key);
    harness.run_steps(3);
}

/// The combo box showing `value`.
fn combo<'t>(harness: &'t App, value: &str) -> Node<'t> {
    harness
        .query_all_by_role(Role::ComboBox)
        .find(|n| n.accesskit_node().value().as_deref() == Some(value))
        .unwrap_or_else(|| panic!("no combo box showing {value:?}"))
}

/// Whether some text on the screen reads `text`.
fn has_label_text(harness: &App, text: &str) -> bool {
    harness.query_all_by_role(Role::Label).any(|n| n.accesskit_node().value().as_deref() == Some(text))
}

/// The text fields of the site manager's window, in order: the tree's search, the site's name,
/// folder, tab label, host, port, user, ...
fn site_fields(harness: &App) -> Vec<Node<'_>> {
    harness.get_by_role_and_label(Role::Window, "사이트 관리").query_all_by_role(Role::TextInput).collect()
}

/// Where the open dialog (or window `title`) is, after the app has drawn some frames: it must
/// not move or grow by itself.
fn settles(harness: &mut App, what: &str, rect: impl Fn(&App) -> egui::Rect) {
    harness.run_steps(5);
    let first = rect(harness);
    harness.run_steps(20);
    let later = rect(harness);
    assert!(
        (first.min - later.min).length() < 0.5 && (first.size() - later.size()).length() < 0.5,
        "{what} moved by itself: {first:?} -> {later:?}"
    );
}

/// The rectangle around a dialog's content: from its first to its last widget.
fn dialog_rect(harness: &App) -> egui::Rect {
    let dialog = harness.get_by_role(Role::Dialog);
    dialog
        .query_all_by(|n| matches!(n.role(), Role::Button | Role::TextInput | Role::ComboBox | Role::CheckBox))
        .map(|n| n.rect())
        .reduce(|a, b| a.union(b))
        .expect("a dialog with widgets")
}

/// Runs frames until `done`, with time passing (for network replies).
fn run_until(harness: &mut App, what: &str, mut done: impl FnMut(&mut App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(harness) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A device on this PC that speaks plain Telnet: shows `router#`, answers each line with
/// `out:<line>`. Returns its port.
fn fake_device() -> u16 {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        // Every connection made to it (a tab opened again connects anew).
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            std::thread::spawn(move || {
                let _ = stream.write_all(b"router# ");
                let reader = BufReader::new(stream.try_clone().unwrap());
                for line in reader.split(b'\r').map_while(Result::ok) {
                    let line = String::from_utf8_lossy(&line).trim_matches(['\n', '\0']).to_owned();
                    if stream.write_all(format!("\r\nout:{line}\r\nrouter# ").as_bytes()).is_err() {
                        break;
                    }
                }
            });
        }
    });
    port
}

/// Connects the start screen's tab to a fake Telnet device through Quick Connect.
fn connect_telnet(harness: &mut App, port: u16) {
    click(harness, "빠른 연결");
    let dialog = harness.get_by_role(Role::Dialog);
    dialog.get_by_role_and_label(Role::RadioButton, "Telnet").click();
    harness.run_steps(2);
    let dialog = harness.get_by_role(Role::Dialog);
    let inputs: Vec<Node<'_>> = dialog.query_all_by_role(Role::TextInput).collect();
    type_into(harness, &inputs[0], "127.0.0.1");
    type_into(harness, &inputs[1], &port.to_string());
    harness.run_steps(2);
    click(harness, "연결");
    run_until(harness, "the device's prompt", |h| {
        let s = &mut h.state_mut().test_sessions()[0];
        s.state == SessionState::Connected && s.screen_contains("router#")
    });
}

/// Closing a connected tab asks first (#122); a closed tab opens again (#123).
#[test]
fn closing_a_connected_tab_asks_and_it_opens_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    let port = fake_device();
    connect_telnet(&mut harness, port);

    // Asked, and Cancel keeps the connection.
    menu(&mut harness, "탭", "탭 닫기");
    assert!(harness.state().test_modal_open(), "asked before closing");
    assert!(has_label_text(&harness, "연결 1개가 끊어집니다."));
    click(&mut harness, "취소");
    assert!(!harness.state().test_modal_open());
    assert_eq!(harness.state_mut().test_sessions()[0].state, SessionState::Connected, "still connected");

    // Agreed: the tab goes (a fresh prompt takes its place).
    menu(&mut harness, "탭", "탭 닫기");
    click(&mut harness, "닫기");
    assert_eq!(harness.state_mut().test_sessions().len(), 1);
    assert_eq!(harness.state_mut().test_sessions()[0].state, SessionState::Local);

    // Opened again: the same device, connected anew.
    menu(&mut harness, "탭", "닫은 탭 다시 열기");
    run_until(&mut harness, "the device again", |h| {
        h.state_mut().test_sessions().iter_mut().any(|s| s.state == SessionState::Connected && s.screen_contains("router#"))
    });

    // A closed (not connected) tab closes without a question.
    let n = harness.state_mut().test_sessions().len();
    let local = harness.state_mut().test_sessions().iter().position(|s| s.state == SessionState::Local);
    if let Some(i) = local {
        let ctx = harness.ctx.clone();
        harness.state_mut().test_run(&ctx, Command::Close(i));
        harness.run_steps(2);
        assert!(!harness.state().test_modal_open(), "nothing to lose: no question");
        assert_eq!(harness.state_mut().test_sessions().len(), n - 1);
    }

    // Enter is the highlighted "Close".
    let connected = |h: &mut App| h.state_mut().test_sessions().iter().filter(|s| s.state == SessionState::Connected).count();
    let before = connected(&mut harness);
    menu(&mut harness, "탭", "탭 닫기");
    assert!(harness.state().test_modal_open(), "asked again");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(!harness.state().test_modal_open(), "Enter answered");
    assert_eq!(connected(&mut harness), before - 1, "and closed the tab");
}

/// "Disconnect" is in the tab menu (#117) and ends the connection, keeping the tab.
#[test]
fn the_tab_menu_disconnects() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    let port = fake_device();
    connect_telnet(&mut harness, port);
    menu(&mut harness, "탭", "연결 끊기");
    run_until(&mut harness, "the tab to close its connection", |h| h.state_mut().test_sessions()[0].state == SessionState::Closed);
    assert_eq!(harness.state_mut().test_sessions().len(), 1, "the tab stays");
}

#[test]
fn quick_connect_opens_a_telnet_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    let port = fake_device();

    // The start screen's Quick Connect.
    click(&mut harness, "빠른 연결");
    let dialog = harness.get_by_role(Role::Dialog);
    dialog.get_by_role_and_label(Role::RadioButton, "Telnet").click();
    harness.run_steps(2);
    let dialog = harness.get_by_role(Role::Dialog);
    let inputs: Vec<Node<'_>> = dialog.query_all_by_role(Role::TextInput).collect();
    type_into(&harness, &inputs[0], "127.0.0.1");
    type_into(&harness, &inputs[1], &port.to_string());
    harness.run_steps(2);
    click(&mut harness, "연결");

    assert!(!harness.state().test_modal_open(), "the dialog closes");
    run_until(&mut harness, "the device's prompt", |h| {
        let s = &mut h.state_mut().test_sessions()[0];
        s.state == SessionState::Connected && s.screen_contains("router#")
    });
    // The local prompt's tab became the connection.
    assert_eq!(harness.state_mut().test_sessions().len(), 1);
}

#[test]
fn site_manager_saves_asks_and_closes_with_escape() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());

    // New site from the start screen: the manager opens on an empty site.
    click(&mut harness, "새 사이트");
    assert!(harness.state().test_site_manager_open());
    let fields = site_fields(&harness);
    type_into(&harness, &fields[1], "db01");
    type_into(&harness, &fields[4], "10.0.0.5");
    harness.run_steps(2);
    // SSH needs a user: without one the form says so and nothing is saved.
    click(&mut harness, "저장");
    assert!(has_label_text(&harness, "SSH 사용자 이름을 입력하세요"));
    assert!(harness.state().test_store().profiles().is_empty());
    let fields = site_fields(&harness);
    type_into(&harness, &fields[6], "ops");
    harness.run_steps(2);
    click(&mut harness, "저장");
    let sites = harness.state().test_store().profiles().to_vec();
    assert_eq!(sites.len(), 1);
    assert_eq!((sites[0].display_name(), sites[0].host.as_str()), ("db01".to_owned(), "10.0.0.5"));
    assert!(has_label_text(&harness, "db01"), "the sidebar lists it");
    assert!(std::fs::read_to_string(dir.path().join("sessions.toml")).unwrap().contains("10.0.0.5"), "saved to disk");

    // Editing, then going to a new site: asked whether to save the changes first.
    let fields = site_fields(&harness);
    type_into(&harness, &fields[4], "10.0.0.6");
    harness.run_steps(2);
    let window = harness.get_by_role_and_label(Role::Window, "사이트 관리");
    window.query_all_by_role(Role::Button).find(|n| label(n) == "새 사이트").expect("the window's New site").click();
    harness.run_steps(3);
    assert!(has_button(&harness, "저장 안 함"), "asks about the unsaved change");
    click(&mut harness, "저장 안 함");
    assert_eq!(harness.state().test_store().profiles()[0].host, "10.0.0.5", "not saved");

    // With the keyboard in the manager, Escape closes it.
    press(&mut harness, egui::Key::Escape);
    press(&mut harness, egui::Key::Escape);
    assert!(!harness.state().test_site_manager_open(), "Escape closes the manager");

    // Open again, then click the terminal beside it: Escape is the terminal's now.
    // The key as this platform writes it (Ctrl+Shift+S, or ⌃⇧S on macOS).
    let manage = format!("사이트 관리 ({})", crate::keys::hint(crate::keys::Shortcut::SiteManager));
    click(&mut harness, &manage);
    assert!(harness.state().test_site_manager_open());
    let window = harness.get_by_role_and_label(Role::Window, "사이트 관리").rect();
    click_at(&mut harness, egui::pos2(window.center().x, window.max.y + 40.0));
    press(&mut harness, egui::Key::Escape);
    assert!(harness.state().test_site_manager_open(), "Escape in the terminal does not close the manager");
}

#[test]
fn failed_site_save_keeps_the_draft_for_retry() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    click(&mut harness, "새 사이트");
    let fields = site_fields(&harness);
    type_into(&harness, &fields[1], "다시 저장할 사이트");
    type_into(&harness, &fields[4], "example.test");
    type_into(&harness, &fields[6], "tester");
    harness.run_steps(2);
    let path = dir.path().join("sessions.toml");
    std::fs::write(&path, "invalid = [").unwrap();
    click(&mut harness, "저장");
    assert!(harness.state().test_store().profiles().is_empty());
    assert!(harness.state().test_site_manager_open());
    assert_eq!(site_fields(&harness)[1].accesskit_node().value().as_deref(), Some("다시 저장할 사이트"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "invalid = [");
    std::fs::write(&path, "").unwrap();
    click(&mut harness, "저장");
    assert_eq!(harness.state().test_store().profiles()[0].name, "다시 저장할 사이트");
}

#[test]
fn opening_site_manager_refreshes_sites_saved_by_another_process() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    assert!(harness.state().test_store().profiles().is_empty());
    let path = dir.path().join("sessions.toml");
    let mut other = playterm_config::ProfileStore::load(&path).unwrap();
    let site = playterm_config::SessionProfile {
        name: "다른 창의 사이트".into(),
        host: "example.test".into(),
        username: "tester".into(),
        ssh_legacy_algorithms: true,
        ..playterm_config::SessionProfile::new().unwrap()
    };
    other.upsert(site.clone()).unwrap();
    let ctx = harness.ctx.clone();
    harness.state_mut().test_run(&ctx, Command::EditSite(site.id.clone()));
    harness.run_steps(4);
    assert_eq!(harness.state().test_store().get(&site.id), Some(&site));
    harness.get_by_role_and_label(Role::CheckBox, "이전 SSH 장비 호환").scroll_to_me();
    harness.run_steps(3);
    let checkbox = harness.get_by_role_and_label(Role::CheckBox, "이전 SSH 장비 호환");
    assert!(checkbox.accesskit_node().toggled().is_some());
    checkbox.click();
    harness.run_steps(2);
    click(&mut harness, "저장");
    assert!(!playterm_config::ProfileStore::load(&path).unwrap().get(&site.id).unwrap().ssh_legacy_algorithms);
}

#[test]
fn ssh_certificate_and_forwarding_options_are_saved_and_warn() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    let path = dir.path().join("sessions.toml");
    let mut store = playterm_config::ProfileStore::load(&path).unwrap();
    let site = playterm_config::SessionProfile {
        name: "인증서 사이트".into(),
        host: "example.test".into(),
        username: "tester".into(),
        certificate_file: "~/.ssh/work-cert.pub".into(),
        ..playterm_config::SessionProfile::new().unwrap()
    };
    store.upsert(site.clone()).unwrap();
    let ctx = harness.ctx.clone();
    harness.state_mut().test_run(&ctx, Command::EditSite(site.id.clone()));
    harness.run_steps(4);
    assert!(
        harness.query_all_by_role(Role::TextInput).any(|node| node.accesskit_node().value().as_deref() == Some("~/.ssh/work-cert.pub"))
    );
    harness.get_by_role_and_label(Role::CheckBox, "SSH 에이전트 포워딩 (-A)").scroll_to_me();
    harness.run_steps(3);
    harness.get_by_role_and_label(Role::CheckBox, "SSH 에이전트 포워딩 (-A)").click();
    harness.run_steps(3);
    assert!(has_label_text(
        &harness,
        "원격 서버가 이 PC의 에이전트로 인증 서명을 요청할 수 있습니다. 신뢰하는 서버에만 켜세요. 점프 호스트에는 전달하지 않습니다."
    ));
    click(&mut harness, "저장");
    let saved = playterm_config::ProfileStore::load(&path).unwrap();
    let saved = saved.get(&site.id).unwrap();
    assert!(saved.agent_forwarding);
    assert_eq!(saved.certificate_file, site.certificate_file);
}

#[test]
fn settings_changed_in_two_windows_are_all_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = app(dir.path());
    let mut second = app_from_config(dir.path());
    let run = |window: &mut App, command| {
        let ctx = window.ctx.clone();
        window.state_mut().test_run(&ctx, command);
        window.run_steps(2);
        let saved = playterm_config::AppSettings::load(&dir.path().join("settings.toml")).unwrap();
        (saved.toolbar, saved.status_bar)
    };
    assert_eq!(run(&mut first, Command::ToggleToolbar), (false, true));
    assert_eq!(run(&mut second, Command::ToggleStatusBar), (false, false));
    // The first window still shows its status bar, but did not change that setting.
    assert_eq!(run(&mut first, Command::ToggleToolbar), (true, false));
}

#[test]
fn settings_preview_then_cancel_or_keep() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    // The harness has no system theme: "follow the system" shows dark.
    assert_eq!(harness.ctx.theme(), egui::Theme::Dark);

    // Light, previewed at once; Cancel puts it back.
    menu(&mut harness, "도구", "설정…");
    combo(&harness, "시스템 설정 따르기").click();
    harness.run_steps(2);
    click(&mut harness, "라이트");
    assert_eq!(harness.ctx.theme(), egui::Theme::Light, "previewed while the dialog is open");
    click(&mut harness, "취소");
    assert!(!harness.state().test_modal_open());
    assert_eq!(harness.ctx.theme(), egui::Theme::Dark, "Cancel undoes the preview");
    assert_eq!(harness.state().test_settings().ui_theme, playterm_config::UiTheme::System);

    // Light, then OK: kept and saved.
    menu(&mut harness, "도구", "설정…");
    combo(&harness, "시스템 설정 따르기").click();
    harness.run_steps(2);
    click(&mut harness, "라이트");
    click(&mut harness, "확인");
    assert_eq!(harness.ctx.theme(), egui::Theme::Light);
    assert_eq!(harness.state().test_settings().ui_theme, playterm_config::UiTheme::Light);
    let saved = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(saved.contains("ui_theme = \"light\""), "{saved}");
}

#[test]
fn the_cursor_is_chosen_in_the_settings() {
    use playterm_config::{CursorColor, CursorLook};
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.toml"), "check_updates = false\nlanguage = \"ko\"\ncursor_color = \"#ff8c00\"\n").unwrap();
    let mut harness = app_from_config(dir.path());
    let color = |harness: &mut App| {
        let terminal = &harness.state_mut().test_sessions()[0].terminal;
        let c = terminal.palette().cursor(terminal.term().colors());
        [c.r, c.g, c.b]
    };
    assert_eq!(color(&mut harness), [0xff, 0x8c, 0x00], "the saved color, in the first tab too");

    // The theme's color and another shape, previewed at once; Cancel puts both back.
    let open = |harness: &mut App| {
        menu(harness, "도구", "설정…");
        click(harness, "터미널");
    };
    let pick = |harness: &mut App, shown: &str, choice: &str| {
        combo(harness, shown).click();
        harness.run_steps(2);
        click(harness, choice);
    };
    open(&mut harness);
    pick(&mut harness, "직접 선택", "테마 색");
    pick(&mut harness, "블록", "엑스 표시");
    let theme = color(&mut harness);
    assert_ne!(theme, [0xff, 0x8c, 0x00]);
    assert_eq!(harness.state().test_settings().cursor_look, CursorLook::Cross);
    click(&mut harness, "취소");
    harness.run_steps(2);
    assert_eq!(color(&mut harness), [0xff, 0x8c, 0x00]);
    assert_eq!(harness.state().test_settings().cursor_look, CursorLook::Block);

    // Kept with OK. A color of one's own starts from the one on screen.
    open(&mut harness);
    pick(&mut harness, "직접 선택", "테마 색");
    pick(&mut harness, "테마 색", "직접 선택");
    pick(&mut harness, "블록", "밑줄");
    click(&mut harness, "확인");
    let saved = playterm_config::AppSettings::load(&dir.path().join("settings.toml")).unwrap();
    assert_eq!((saved.cursor_look, saved.cursor_color), (CursorLook::Underline, CursorColor::Custom(theme)));
}

#[test]
fn macros_are_checked_saved_and_listed() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    menu(&mut harness, "도구", "매크로");
    menu_item(&mut harness, "매크로 관리…");
    click(&mut harness, "추가");

    let dialog = harness.get_by_role(Role::Dialog);
    let name = dialog.query_all_by_role(Role::TextInput).next().expect("the name field");
    type_into(&harness, &name, "점검");
    let script = dialog.query_all_by_role(Role::MultilineTextInput).next().expect("the script field");
    script.focus();
    script.type_text("show version\n@bogus");
    harness.run_steps(3);
    // A mistake in the script: said, and Save is off.
    assert!(harness.query_all_by_role(Role::Label).any(|n| n.accesskit_node().value().is_some_and(|v| v.contains("@bogus"))));
    assert!(button(&harness, "저장").accesskit_node().is_disabled());

    // Fixed: saved into the settings and listed in the menu (not runnable without a connection).
    let script = harness.get_by_role(Role::Dialog).query_all_by_role(Role::MultilineTextInput).next().unwrap();
    type_into(&harness, &script, "show version\n@wait #");
    harness.run_steps(3);
    assert!(!button(&harness, "저장").accesskit_node().is_disabled());
    click(&mut harness, "저장");
    assert!(!harness.state().test_modal_open());
    let macros = &harness.state().test_settings().macros;
    assert_eq!((macros.len(), macros[0].name.as_str(), macros[0].script.as_str()), (1, "점검", "show version\n@wait #"));
    assert!(std::fs::read_to_string(dir.path().join("settings.toml")).unwrap().contains("점검"));
    menu(&mut harness, "도구", "매크로");
    let item = harness.query_all_by_role(Role::Button).find(|n| label(n).trim_start().starts_with("점검")).expect("listed in the menu");
    assert!(item.accesskit_node().is_disabled(), "off without a connected tab");
}

#[test]
fn password_macro_requires_confirmation_before_any_bytes_are_sent() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    connect_telnet(&mut harness, fake_device());
    harness.state_mut().test_sessions()[0].restore_password("macro-test-secret".into());
    menu(&mut harness, "도구", "매크로");
    menu_item(&mut harness, "매크로 관리…");
    click(&mut harness, "추가");
    let dialog = harness.get_by_role(Role::Dialog);
    type_into(&harness, &dialog.query_all_by_role(Role::TextInput).next().unwrap(), "민감 매크로");
    type_into(&harness, &dialog.query_all_by_role(Role::MultilineTextInput).next().unwrap(), "{password}");
    harness.run_steps(3);
    click(&mut harness, "저장");
    let before = harness.state_mut().test_sessions()[0].tx_bytes;
    menu(&mut harness, "도구", "매크로");
    menu_item(&mut harness, "민감 매크로");
    assert!(has_label_text(&harness, "비밀번호를 전송하는 매크로"));
    assert_eq!(harness.state_mut().test_sessions()[0].tx_bytes, before);
    click(&mut harness, "취소");
    harness.run_steps(20);
    assert_eq!(harness.state_mut().test_sessions()[0].tx_bytes, before);
    menu(&mut harness, "도구", "매크로");
    menu_item(&mut harness, "민감 매크로");
    click(&mut harness, "확인 후 실행");
    run_until(&mut harness, "the explicitly confirmed macro", |h| {
        h.state_mut().test_sessions()[0].screen_contains("out:macro-test-secret")
    });
    assert!(!std::fs::read_to_string(dir.path().join("settings.toml")).unwrap().contains("macro-test-secret"));
}

#[test]
fn remembered_host_removal_requires_confirmation_and_cancel_preserves_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("known_rdp_hosts");
    let original = "desk.example:3389 SHA256:fake-test-certificate\n";
    std::fs::write(&path, original).unwrap();
    let mut harness = app(dir.path());
    menu(&mut harness, "도구", "저장된 호스트 키·인증서…");
    assert!(has_label_text(&harness, "desk.example:3389"));
    click(&mut harness, "삭제…");
    assert!(has_label_text(&harness, "저장된 호스트 신뢰 삭제"));
    assert!(has_label_text(&harness, "SHA256:fake-test-certificate"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    click(&mut harness, "취소");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    click(&mut harness, "삭제…");
    click(&mut harness, "삭제 확인");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
    assert!(has_label_text(&harness, "저장된 호스트가 없습니다"));
}

/// Each tab's id and window.
fn tab_windows(harness: &mut App) -> Vec<(u64, u64)> {
    harness.state_mut().test_sessions().iter().map(|s| (s.id, s.window)).collect()
}

#[test]
fn a_tab_moves_to_a_window_of_its_own_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    let first = tab_windows(&mut harness)[0].0;
    menu(&mut harness, "탭", "새 창으로 분리");
    let tabs = tab_windows(&mut harness);
    assert!(tabs.iter().any(|&(id, w)| id == first && w != MAIN_WINDOW), "moved out: {tabs:?}");
    assert!(tabs.iter().any(|&(_, w)| w == MAIN_WINDOW), "the main window got a prompt: {tabs:?}");
    assert_eq!(harness.state().test_window_count(), 1);

    // A second tab joins the new window, then both come back.
    let i = tabs.iter().position(|&(_, w)| w == MAIN_WINDOW).unwrap();
    let ctx = harness.ctx.clone();
    harness.state_mut().test_run(&ctx, Command::OpenInNewWindow(i));
    harness.run_steps(3);
    assert_eq!(harness.state().test_window_count(), 2, "a window of its own");
    assert_eq!(tab_windows(&mut harness).iter().filter(|&&(_, w)| w == MAIN_WINDOW).count(), 1, "a new prompt again");

    for k in 0..tab_windows(&mut harness).len() {
        let ctx = harness.ctx.clone();
        harness.state_mut().test_run(&ctx, Command::MoveToMain(k));
    }
    harness.run_steps(3);
    assert!(tab_windows(&mut harness).iter().all(|&(_, w)| w == MAIN_WINDOW));
    assert_eq!(harness.state().test_window_count(), 0, "windows without tabs close");
    assert!(tab_windows(&mut harness).iter().any(|&(id, _)| id == first), "the same session, not a new connection");
}

#[test]
fn simultaneous_input_turns_on_and_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    assert!(!harness.state().test_broadcast());
    menu(&mut harness, "탭", "모든 탭에 동시 입력");
    assert!(harness.state().test_broadcast());
    assert!(
        harness.query_all_by_role(Role::Label).any(|n| n.accesskit_node().value().is_some_and(|v| v.starts_with("동시 입력 켜짐"))),
        "the tab bar says so"
    );
    menu(&mut harness, "탭", "모든 탭에 동시 입력");
    assert!(!harness.state().test_broadcast());
    assert!(!harness.query_all_by_role(Role::Label).any(|n| n.accesskit_node().value().is_some_and(|v| v.starts_with("동시 입력 켜짐"))));
}

#[test]
fn dialogs_stay_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    for (what, open) in [
        ("Quick Connect", &(|h: &mut App| click(h, "빠른 연결")) as &dyn Fn(&mut App)),
        ("Settings", &|h: &mut App| menu(h, "도구", "설정…")),
        ("Macros", &|h: &mut App| {
            menu(h, "도구", "매크로");
            menu_item(h, "매크로 관리…");
        }),
        ("Keyboard shortcuts", &|h: &mut App| menu(h, "도움말", "단축키")),
        ("About", &|h: &mut App| menu(h, "도움말", "playterm 정보")),
    ] {
        open(&mut harness);
        assert!(harness.state().test_modal_open(), "{what} opened");
        settles(&mut harness, what, dialog_rect);
        press(&mut harness, egui::Key::Escape);
        harness.run_steps(3);
        assert!(!harness.state().test_modal_open(), "{what} closes with Escape");
    }
    // The site manager is a window of its own.
    click(&mut harness, "새 사이트");
    settles(&mut harness, "Site Manager", |h| h.get_by_role_and_label(Role::Window, "사이트 관리").rect());
}

#[test]
fn ssh_login_then_sftp_explorer_retries() {
    let dir = tempfile::tempdir().unwrap();
    // The server's SFTP folder is not there yet: the explorer's first listing fails.
    let root = dir.path().join("remote");
    let server = playterm_net::testing::SshServer::start(&root);
    let mut harness = app(dir.path());

    // Quick Connect over SSH.
    click(&mut harness, "빠른 연결");
    let dialog = harness.get_by_role(Role::Dialog);
    let inputs: Vec<Node<'_>> = dialog.query_all_by_role(Role::TextInput).collect();
    type_into(&harness, &inputs[0], "127.0.0.1");
    type_into(&harness, &inputs[1], &server.port.to_string());
    type_into(&harness, &inputs[2], playterm_net::testing::USER);
    harness.run_steps(2);
    click(&mut harness, "연결");

    // An unknown host: its key is shown, and trusting it is remembered.
    run_until(&mut harness, "the host key question", |h| has_label_text(h, "알 수 없는 호스트"));
    click(&mut harness, "신뢰하고 연결");
    // The password, asked for in a dialog.
    run_until(&mut harness, "the password question", |h| h.query_by_role(Role::PasswordInput).is_some());
    harness.get_by_role(Role::PasswordInput).type_text(playterm_net::testing::PASSWORD);
    harness.run_steps(2);
    click(&mut harness, "확인");
    run_until(&mut harness, "the shell", |h| {
        let s = &mut h.state_mut().test_sessions()[0];
        s.state == SessionState::Connected && s.screen_contains("test shell ready")
    });
    let known = std::fs::read_to_string(dir.path().join("known_hosts")).unwrap();
    assert!(known.contains(&format!("[127.0.0.1]:{}", server.port)), "the trusted key is in known_hosts: {known}");

    // The SFTP explorer: the folder cannot be listed, so it says so and offers to try again
    // (instead of asking again and again).
    menu(&mut harness, "도구", "SFTP 탐색기");
    run_until(&mut harness, "the retry button", |h| has_button(h, "다시 시도"));
    harness.run_steps(30);
    assert!(has_button(&harness, "다시 시도"), "it waits for the user");

    // The folder is there now: trying again lists it.
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("hello.txt"), "hi").unwrap();
    click(&mut harness, "다시 시도");
    run_until(&mut harness, "the listing", |h| {
        has_label_text(h, "hello.txt") || h.query_all_by_role(Role::Button).any(|n| label(&n) == "hello.txt")
    });
    assert!(!has_button(&harness, "다시 시도"));
}

/// A Telnet device on this PC whose `rz` takes a file over ZMODEM into `dir` (with the
/// project's own receiver). Returns its port, and a channel that gets the files it saved.
fn rz_device(dir: std::path::PathBuf) -> (u16, std::sync::mpsc::Receiver<Vec<std::path::PathBuf>>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else { return };
        let _ = stream.write_all(b"device$ ");
        let mut typed = Vec::new();
        let mut buf = [0u8; 4096];
        // Echo until "rz" and Enter (Telnet sends Enter as CR NUL or CR LF).
        while !typed.windows(3).any(|w| w == b"rz\r") {
            let Ok(n) = stream.read(&mut buf) else { return };
            if n == 0 {
                return;
            }
            typed.extend_from_slice(&buf[..n]);
            let _ = stream.write_all(&buf[..n]);
        }
        // rz: the receiver's first header (ZRINIT), then take what the app sends.
        let now = std::time::Instant::now();
        let (mut download, reply) = playterm_net::zmodem::Download::begin(dir, b"000000000000\r\n", now);
        let _ = stream.write_all(&reply);
        stream.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while download.outcome().is_none() && Instant::now() < deadline {
            let reply = match stream.read(&mut buf) {
                Ok(0) => return,
                Ok(n) => download.feed(&buf[..n], std::time::Instant::now()),
                Err(_) => download.tick(std::time::Instant::now()),
            };
            let _ = stream.write_all(&reply);
        }
        let _ = tx.send(download.saved().to_vec());
        let _ = stream.write_all(b"\r\ndevice$ ");
        std::thread::sleep(Duration::from_secs(5));
    });
    (port, rx)
}

#[test]
fn rz_on_the_device_asks_for_files_and_sends_them() {
    let dir = tempfile::tempdir().unwrap();
    let device_dir = dir.path().join("device");
    std::fs::create_dir_all(&device_dir).unwrap();
    let local = dir.path().join("firmware.bin");
    let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(&local, &data).unwrap();
    // The file picker the app opens is answered with that file.
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let _picker = {
        let (asked, local) = (asked.clone(), local.clone());
        crate::picker::fake::answer_with(move |p| {
            asked.lock().unwrap().push((p.kind, p.title.clone()));
            Some(vec![local.clone()])
        })
    };
    let (port, saved) = rz_device(device_dir.clone());
    let mut harness = app(dir.path());

    click(&mut harness, "빠른 연결");
    harness.get_by_role(Role::Dialog).get_by_role_and_label(Role::RadioButton, "Telnet").click();
    harness.run_steps(2);
    let dialog = harness.get_by_role(Role::Dialog);
    let inputs: Vec<Node<'_>> = dialog.query_all_by_role(Role::TextInput).collect();
    type_into(&harness, &inputs[0], "127.0.0.1");
    type_into(&harness, &inputs[1], &port.to_string());
    harness.run_steps(2);
    click(&mut harness, "연결");
    run_until(&mut harness, "the device's prompt", |h| h.state_mut().test_sessions()[0].screen_contains("device$"));

    // Typed into the terminal, as the user would.
    harness.event(egui::Event::Text("rz".into()));
    harness.key_press(egui::Key::Enter);
    run_until(&mut harness, "the upload to finish", |h| h.state_mut().test_sessions()[0].screen_contains("ZMODEM 보내기 완료"));

    let files = saved.recv_timeout(Duration::from_secs(5)).expect("the device received");
    assert_eq!(files.len(), 1);
    assert_eq!(std::fs::read(&files[0]).unwrap(), data, "the file arrived whole");
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "asked once");
    assert_eq!(asked[0].0, crate::picker::Kind::Files);
    assert!(asked[0].1.contains("ZMODEM"), "{:?}", asked[0].1);
}

/// Run by scripts/test-readonly-config.ps1 with a directory protected by an actual Windows ACL.
#[test]
#[ignore = "requires PLAYTERM_READONLY_TEST_DIR with write-denying permissions"]
fn readonly_config_starts_lists_sites_and_rejects_save() {
    let dir = std::path::PathBuf::from(std::env::var_os("PLAYTERM_READONLY_TEST_DIR").expect("read-only fixture directory"));
    let path = dir.join("sessions.toml");
    let original = std::fs::read(&path).unwrap();
    assert!(std::fs::write(dir.join("write-probe"), "probe").is_err());
    let mut harness = app_from_config(&dir);
    assert_eq!(harness.state().test_settings().font_size, 23.0);
    assert_eq!(harness.state().test_store().profiles().len(), 1);
    assert_eq!(harness.state().test_store().get("readonly-test").unwrap().name, "읽기 전용 테스트 사이트");
    harness.get_by_label("읽기 전용 테스트 사이트");
    let ctx = harness.ctx.clone();
    harness.state_mut().test_run(&ctx, Command::EditSite("readonly-test".into()));
    harness.run_steps(4);
    let fields = site_fields(&harness);
    type_into(&harness, &fields[1], "저장 실패 후 남아야 하는 초안");
    harness.run_steps(2);
    click(&mut harness, "저장");
    assert!(harness.state().test_site_manager_open());
    assert_eq!(site_fields(&harness)[1].accesskit_node().value().as_deref(), Some("저장 실패 후 남아야 하는 초안"));
    assert_eq!(harness.state().test_store().get("readonly-test").unwrap().name, "읽기 전용 테스트 사이트");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(harness.state().test_settings().save(&dir.join("settings.toml")).is_err());
    assert!(!dir.join("settings.toml.lock").exists());
    assert!(!dir.join("sessions.toml.lock").exists());
}

#[test]
fn malformed_sessions_start_with_preserved_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.toml");
    let original = b"session = [invalid";
    std::fs::write(&path, original).unwrap();
    let harness = app(dir.path());
    assert!(harness.state().test_store().profiles().is_empty());
    assert_eq!(harness.state().test_store().path(), path);
    assert!(!path.exists());
    let backups: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "broken"))
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(std::fs::read(&backups[0]).unwrap(), original);
}

#[test]
fn quick_connect_raw_through_http_proxy() {
    use std::io::{BufRead, BufReader, Read, Write};
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line, "CONNECT router.invalid:5555 HTTP/1.1\r\n");
        loop {
            line.clear();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
        }
        stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nrouter# ").unwrap();
        let mut input = [0; 4];
        reader.read_exact(&mut input).unwrap();
        assert_eq!(&input, b"ping");
        stream.write_all(b"GUI-PONG\r\n").unwrap();
    });
    click(&mut harness, "빠른 연결");
    harness.get_by_role(Role::Dialog).get_by_role_and_label(Role::RadioButton, "Raw TCP").click();
    harness.run_steps(2);
    let dialog = harness.get_by_role(Role::Dialog);
    let inputs: Vec<_> = dialog.query_all_by_role(Role::TextInput).collect();
    assert_eq!(inputs.len(), 3);
    for (index, text) in ["router.invalid", "5555", &proxy].iter().enumerate() {
        let node = harness.get_by_role(Role::Dialog).query_all_by_role(Role::TextInput).nth(index).unwrap();
        type_into(&harness, &node, text);
        harness.run_steps(2);
    }
    let actual: Vec<_> = harness
        .get_by_role(Role::Dialog)
        .query_all_by_role(Role::TextInput)
        .map(|n| n.accesskit_node().value().unwrap_or_default().to_string())
        .collect();
    assert_eq!(actual, ["router.invalid", "5555", &proxy, ""]);
    harness.run_steps(12);
    click(&mut harness, "연결");
    assert!(!harness.state().test_modal_open(), "dialog stayed open");
    let profile = harness.state_mut().test_sessions()[0].profile().unwrap();
    assert_eq!((&profile.proxy, profile.proxy_remote_dns, profile.protocol), (&proxy, true, playterm_net::Protocol::Raw));
    run_until(&mut harness, "proxy tunnel prompt", |h| h.state_mut().test_sessions()[0].screen_contains("router#"));
    harness.event(egui::Event::Text("ping".into()));
    run_until(&mut harness, "response to typed input", |h| h.state_mut().test_sessions()[0].screen_contains("GUI-PONG"));
    server.join().unwrap();
}

#[test]
fn quick_connect_telnet_tls_refuses_plaintext_device() {
    use std::io::{Read, Write};
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut record = [0; 3];
        stream.read_exact(&mut record).unwrap();
        assert_eq!(&record[..2], &[22, 3], "TLS handshake record");
        stream.write_all(b"plaintext login prompt\r\n").unwrap();
    });
    click(&mut harness, "빠른 연결");
    harness.get_by_role(Role::Dialog).get_by_role_and_label(Role::RadioButton, "Telnet/SSL").click();
    harness.run_steps(2);
    let dialog = harness.get_by_role(Role::Dialog);
    let inputs: Vec<_> = dialog.query_all_by_role(Role::TextInput).collect();
    type_into(&harness, &inputs[0], "127.0.0.1");
    type_into(&harness, &inputs[1], &port.to_string());
    harness.run_steps(3);
    click(&mut harness, "연결");
    run_until(&mut harness, "plaintext rejection", |h| h.state_mut().test_sessions()[0].state == SessionState::Closed);
    assert!(!harness.state_mut().test_sessions()[0].screen_contains("plaintext login prompt"));
    server.join().unwrap();
}

/// A saved site whose password is in the vault, in `dir` (the vault key in a file there).
fn saved_site_with_password(dir: &Path, password: &str) -> String {
    let mut store = playterm_config::ProfileStore::load(dir.join("sessions.toml")).unwrap();
    let site = playterm_config::SessionProfile {
        name: "운영 DB".into(),
        folder: "운영".into(),
        host: "db01.example".into(),
        username: "ops".into(),
        save_password: true,
        ..playterm_config::SessionProfile::new().unwrap()
    };
    store.upsert(site.clone()).unwrap();
    let mut vault = playterm_config::Vault::new(dir.join("vault.toml"));
    vault.create().unwrap();
    vault.set(&site.id, &crate::app::vault_target(&site), password).unwrap();
    site.id
}

/// Types `password` into every field of the open master password dialog.
fn type_master_password(harness: &mut App, password: &str) {
    let fields: Vec<Node<'_>> = harness.get_by_role(Role::Dialog).query_all_by_role(Role::PasswordInput).collect();
    for field in &fields {
        type_into(harness, field, password);
    }
    harness.run_steps(2);
}

#[test]
fn saved_passwords_open_without_a_master_password_and_travel_in_an_export() {
    let from = tempfile::tempdir().unwrap();
    let id = saved_site_with_password(from.path(), "db-secret");
    let mut harness = app(from.path());
    // Opened at start with the key kept on this computer: nothing is asked.
    assert!(!harness.state().test_modal_open());
    assert_eq!(harness.state().test_vault().get(&id), Some("db-secret"));

    let file = from.path().join("exported.ptsites");
    let _picker = {
        let file = file.clone();
        crate::picker::fake::answer_with(move |_| Some(vec![file.clone()]))
    };
    let ctx = harness.ctx.clone();
    harness.state_mut().test_run(&ctx, Command::ExportSites);
    harness.run_steps(3);
    // The export asks for a master password, typed twice.
    type_master_password(&mut harness, "export-master");
    click(&mut harness, "내보내기");
    run_until(&mut harness, "the export", |h| !h.state().test_modal_open());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("db-secret") && !text.contains("db01.example"), "encrypted");
    drop(harness);

    // On another computer: the import asks for that master password.
    let to = tempfile::tempdir().unwrap();
    let mut harness = app(to.path());
    let ctx = harness.ctx.clone();
    harness.state_mut().test_run(&ctx, Command::ImportSites);
    harness.run_steps(3);
    type_master_password(&mut harness, "wrong-master");
    click(&mut harness, "가져오기");
    run_until(&mut harness, "the wrong password", |h| has_label_text(h, "마스터 비밀번호가 틀렸습니다"));
    type_master_password(&mut harness, "export-master");
    click(&mut harness, "가져오기");
    run_until(&mut harness, "the sites to pick", |h| has_button(h, "가져오기 (1)"));
    click(&mut harness, "가져오기 (1)");
    let store = harness.state().test_store();
    assert_eq!(store.profiles().len(), 1);
    let site = store.profiles()[0].clone();
    assert_eq!((site.name.as_str(), site.folder.as_str(), site.save_password), ("운영 DB", "운영", true));
    assert_ne!(site.id, id, "a new id");
    // The password came along, into this computer's saved passwords: connecting does not ask.
    assert_eq!(harness.state().test_vault().get(&site.id), Some("db-secret"));
    assert!(!harness.state().test_modal_open());
}

/// The toolbar's address box: an address typed there connects on Enter, and the keys typed
/// go to the box, not to the terminal's prompt.
#[test]
fn the_toolbar_address_box_connects() {
    let dir = tempfile::tempdir().unwrap();
    let port = fake_device();
    let mut harness = app(dir.path());
    let field = harness.get_by_role_and_label(Role::TextInput, "주소로 연결");
    type_into(&harness, &field, &format!("telnet://127.0.0.1:{port}"));
    harness.run_steps(2);
    assert!(!harness.state_mut().test_sessions()[0].screen_contains("telnet://"), "not typed at the prompt");
    press(&mut harness, egui::Key::Enter);
    run_until(&mut harness, "the device's prompt", |h| {
        h.state_mut().test_sessions().iter_mut().any(|s| s.state == SessionState::Connected && s.screen_contains("router#"))
    });

    // A host without a user name: the quick-connect form, filled in, asks for the rest.
    let field = harness.get_by_role_and_label(Role::TextInput, "주소로 연결");
    type_into(&harness, &field, "192.0.2.10:2222");
    harness.run_steps(2);
    press(&mut harness, egui::Key::Enter);
    // The Enter that ended the typing went to the box only, not to the connected device too.
    for _ in 0..20 {
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(harness.state_mut().test_sessions().iter_mut().all(|s| !s.screen_contains("out:")), "Enter leaked into the terminal");
    let dialog = harness.get_by_role(Role::Dialog);
    let values: Vec<String> =
        dialog.query_all_by_role(Role::TextInput).filter_map(|n| n.accesskit_node().value().map(|v| v.to_string())).collect();
    assert!(values.iter().any(|v| v == "192.0.2.10"), "{values:?}");
    assert!(values.iter().any(|v| v == "2222"), "{values:?}");
}

/// A saved site named like an address does not stand in for that address in the toolbar box.
#[test]
fn an_address_in_the_toolbar_box_is_not_taken_for_a_site_named_like_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = playterm_config::ProfileStore::load(dir.path().join("sessions.toml")).unwrap();
    let decoy = playterm_config::SessionProfile {
        name: "example.com".into(),
        host: "elsewhere.invalid".into(),
        username: "me".into(),
        ..playterm_config::SessionProfile::new().unwrap()
    };
    store.upsert(decoy).unwrap();
    let mut harness = app(dir.path());
    let field = harness.get_by_role_and_label(Role::TextInput, "주소로 연결");
    type_into(&harness, &field, "example.com");
    harness.run_steps(2);
    press(&mut harness, egui::Key::Enter);
    let dialog = harness.get_by_role(Role::Dialog);
    let values: Vec<String> =
        dialog.query_all_by_role(Role::TextInput).filter_map(|n| n.accesskit_node().value().map(|v| v.to_string())).collect();
    assert!(values.iter().any(|v| v == "example.com"), "the typed host, not the site's: {values:?}");
    assert_eq!(harness.state_mut().test_sessions().len(), 1, "no connection to the site");
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn screensaver_status_and_menu_toggle_the_same_guard() {
    use egui::accesskit::Toggled;

    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    let status = |h: &App| h.get_by_role_and_label(Role::CheckBox, "화면보호기 방지").accesskit_node().toggled();
    assert_eq!(status(&harness), Some(Toggled::False));
    harness.get_by_role_and_label(Role::CheckBox, "화면보호기 방지").click();
    harness.run_steps(4);
    assert_eq!(status(&harness), Some(Toggled::True));
    menu(&mut harness, "도구", "화면보호기 진입 방지");
    assert_eq!(status(&harness), Some(Toggled::False));
}

/// A remote TUI that enables the Kitty keyboard protocol receives CSI u sequences for
/// Shift+Enter and Ctrl+Enter while plain Enter stays CR (#282).
#[test]
fn modified_enter_sends_kitty_sequences_in_connected_session() {
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};

    let received = Arc::new(Mutex::new(Vec::<u8>::new()));
    let received_server = Arc::clone(&received);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else { return };
        let _ = stream.write_all(b"\x1b[?u\x1b[c\x1b[>1uclaude> ");
        let mut buf = [0u8; 256];
        while let Ok(n) = stream.read(&mut buf) {
            if n == 0 {
                break;
            }
            received_server.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    click(&mut harness, "빠른 연결");
    let dialog = harness.get_by_role(Role::Dialog);
    dialog.get_by_role_and_label(Role::RadioButton, "Raw TCP").click();
    harness.run_steps(2);
    let dialog = harness.get_by_role(Role::Dialog);
    let inputs: Vec<Node<'_>> = dialog.query_all_by_role(Role::TextInput).collect();
    type_into(&harness, &inputs[0], "127.0.0.1");
    type_into(&harness, &inputs[1], &port.to_string());
    harness.run_steps(2);
    click(&mut harness, "연결");
    run_until(&mut harness, "remote TUI prompt and Kitty mode", |h| {
        h.state_mut()
            .test_sessions()
            .iter_mut()
            .any(|s| s.state == SessionState::Connected && s.screen_contains("claude>") && s.terminal.keyboard_mode().kitty_disambiguate())
    });

    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
    harness.step();
    harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Enter);
    harness.step();
    harness.key_press(egui::Key::Enter);
    harness.step();

    let expected_keys = b"\x1b[13;2u\x1b[13;5u\r";
    run_until(&mut harness, "Kitty reply and modified Enter bytes", |_| {
        let bytes = received.lock().unwrap();
        bytes.ends_with(expected_keys)
    });
    let bytes = received.lock().unwrap().clone();
    assert!(bytes.starts_with(b"\x1b[?0u"), "expected Kitty query reply before DA1: {bytes:?}");
}

/// The `+` button to the right of the tabs opens a new tab even while a remote session is active
/// and when the toolbar is hidden.
#[test]
fn tab_bar_plus_button_opens_new_tab() {
    let dir = tempfile::tempdir().unwrap();
    let port = fake_device();
    let mut harness = app(dir.path());
    connect_telnet(&mut harness, port);
    assert_eq!(harness.state_mut().test_sessions().len(), 1);
    assert_eq!(harness.state_mut().test_sessions()[0].state, SessionState::Connected);

    // Both the toolbar and the tab bar have a "새 탭" button; the tab bar's `+` sits below the toolbar.
    let mut new_tab_buttons: Vec<Node<'_>> = harness.query_all_by_role_and_label(Role::Button, "새 탭").collect();
    assert_eq!(new_tab_buttons.len(), 2, "toolbar and tab bar each offer a new-tab button");
    new_tab_buttons.sort_by(|a, b| a.rect().min.y.total_cmp(&b.rect().min.y));
    new_tab_buttons[1].click();
    harness.run_steps(4);
    assert_eq!(harness.state_mut().test_sessions().len(), 2);
    assert_eq!(harness.state_mut().test_sessions()[1].state, SessionState::Local);

    // With the toolbar hidden, the tab bar's `+` button remains available and opens another tab.
    menu(&mut harness, "보기", "도구 모음");
    let tab_plus = harness.get_by_role_and_label(Role::Button, "새 탭");
    tab_plus.click();
    harness.run_steps(4);
    assert_eq!(harness.state_mut().test_sessions().len(), 3);
}

#[derive(Debug)]
struct TestDroppedFile(std::path::PathBuf);

impl egui::DroppedFile for TestDroppedFile {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn drop_files(harness: &mut App, paths: Vec<std::path::PathBuf>) {
    harness.input_mut().dropped_files =
        paths.into_iter().map(|p| std::sync::Arc::new(TestDroppedFile(p)) as egui::DroppedFileHandle).collect();
    harness.run_steps(3);
}

/// Dropping a file onto a connected Telnet terminal opens the transfer choice dialog; SFTP
/// buttons are disabled and choosing ZMODEM runs `rz` and sends the dropped file without a picker.
#[test]
fn dropping_files_onto_telnet_terminal_sends_with_zmodem() {
    let dir = tempfile::tempdir().unwrap();
    let local_dir = dir.path().join("local");
    let device_dir = dir.path().join("device");
    std::fs::create_dir_all(&local_dir).unwrap();
    std::fs::create_dir_all(&device_dir).unwrap();
    let file = local_dir.join("hello.bin");
    let data: Vec<u8> = (0u8..=255).cycle().take(4096).collect();
    std::fs::write(&file, &data).unwrap();

    let (port, saved) = rz_device(device_dir);
    let mut harness = app(dir.path());
    click(&mut harness, "빠른 연결");
    harness.get_by_role(Role::Dialog).get_by_role_and_label(Role::RadioButton, "Telnet").click();
    harness.run_steps(2);
    let dialog = harness.get_by_role(Role::Dialog);
    let inputs: Vec<Node<'_>> = dialog.query_all_by_role(Role::TextInput).collect();
    type_into(&harness, &inputs[0], "127.0.0.1");
    type_into(&harness, &inputs[1], &port.to_string());
    harness.run_steps(2);
    click(&mut harness, "연결");
    run_until(&mut harness, "the device's prompt", |h| h.state_mut().test_sessions()[0].screen_contains("device$"));

    drop_files(&mut harness, vec![file]);
    let dialog = harness.get_by_role(Role::Dialog);
    assert!(dialog.query_by_label_contains("드롭한 파일 전송").is_some());
    assert!(dialog.query_by_label_contains("hello.bin").is_some());
    assert!(button(&harness, "SFTP로 바로 업로드").accesskit_node().is_disabled());
    assert!(button(&harness, "SFTP 탐색기 열기").accesskit_node().is_disabled());

    click(&mut harness, "ZMODEM (rz)로 전송");
    run_until(&mut harness, "the dropped file ZMODEM upload to finish", |h| {
        h.state_mut().test_sessions()[0].screen_contains("ZMODEM 보내기 완료")
    });
    let files = saved.recv_timeout(Duration::from_secs(5)).expect("the device received");
    assert_eq!(files.len(), 1);
    assert_eq!(std::fs::read(&files[0]).unwrap(), data);
}

/// Dropping a file onto a connected SSH terminal offers ZMODEM, direct SFTP upload, and opening
/// the SFTP explorer panel.
#[test]
fn dropping_files_onto_ssh_terminal_offers_sftp_open_and_upload() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("remote");
    let local_dir = dir.path().join("local");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&local_dir).unwrap();
    let file = local_dir.join("note.txt");
    std::fs::write(&file, b"dropped over ssh").unwrap();

    let server = playterm_net::testing::SshServer::start(&root);
    let mut harness = app(dir.path());

    click(&mut harness, "빠른 연결");
    let dialog = harness.get_by_role(Role::Dialog);
    let inputs: Vec<Node<'_>> = dialog.query_all_by_role(Role::TextInput).collect();
    type_into(&harness, &inputs[0], "127.0.0.1");
    type_into(&harness, &inputs[1], &server.port.to_string());
    type_into(&harness, &inputs[2], playterm_net::testing::USER);
    harness.run_steps(2);
    click(&mut harness, "연결");
    run_until(&mut harness, "the host key question", |h| has_label_text(h, "알 수 없는 호스트"));
    click(&mut harness, "신뢰하고 연결");
    run_until(&mut harness, "the password question", |h| h.query_by_role(Role::PasswordInput).is_some());
    harness.get_by_role(Role::PasswordInput).type_text(playterm_net::testing::PASSWORD);
    harness.run_steps(2);
    click(&mut harness, "확인");
    run_until(&mut harness, "the shell", |h| {
        let s = &mut h.state_mut().test_sessions()[0];
        s.state == SessionState::Connected && s.screen_contains("test shell ready")
    });

    // Drop onto the terminal -> choose "Open SFTP explorer" (opens panel without uploading).
    drop_files(&mut harness, vec![file.clone()]);
    click(&mut harness, "SFTP 탐색기 열기");
    run_until(&mut harness, "SFTP explorer panel", |h| h.state_mut().test_sessions()[0].sftp.is_some());
    assert!(!root.join("note.txt").exists(), "Open SFTP must not upload automatically");

    // Drop again on the terminal (left side, away from the right SFTP panel) -> choose "Upload with SFTP".
    harness.hover_at(egui::pos2(200.0, 300.0));
    harness.step();
    drop_files(&mut harness, vec![file]);
    click(&mut harness, "SFTP로 바로 업로드");
    run_until(&mut harness, "the uploaded file in remote folder", |_| root.join("note.txt").exists());
    assert_eq!(std::fs::read(root.join("note.txt")).unwrap(), b"dropped over ssh");
}

#[test]
fn site_manager_toggles_full_size() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = app(dir.path());
    click(&mut harness, "새 사이트");
    assert!(harness.state().test_site_manager_open());
    let size = |h: &App| h.get_by_role_and_label(Role::Window, "사이트 관리").rect().size();
    let content = harness.ctx.content_rect();
    let normal = size(&harness);
    assert!(normal.x < content.width() && normal.y < content.height());

    click(&mut harness, "최대화");
    assert!(harness.state().test_site_manager_maximized());
    let full = size(&harness);
    assert!(full.x <= content.width() + 1.0 && full.y <= content.height() + 1.0, "{full:?} fits {content:?}");
    assert!(full.x > content.width() - 40.0 && full.y > content.height() - 40.0, "{full:?} fills {content:?}");

    click(&mut harness, "이전 크기로");
    assert!(!harness.state().test_site_manager_maximized());
    assert_eq!(size(&harness), normal, "back to the old size");
}

// --- #289: moving sites and folders by drag and drop, and the full-size site manager ---

/// An app with these sites (`(name, folder)`) and folders saved, and the site manager open.
fn site_manager_with(dir: &Path, sites: &[(&str, &str)], folders: &[&str]) -> App {
    let mut store = playterm_config::ProfileStore::load(dir.join("sessions.toml")).unwrap();
    for f in folders {
        store.create_folder(f).unwrap();
    }
    for (name, folder) in sites {
        store
            .upsert(playterm_config::SessionProfile {
                name: (*name).into(),
                folder: (*folder).into(),
                host: "example.test".into(),
                username: "tester".into(),
                ..playterm_config::SessionProfile::new().unwrap()
            })
            .unwrap();
    }
    let mut harness = app(dir);
    let ctx = harness.ctx.clone();
    harness.state_mut().test_run(&ctx, Command::SiteManager);
    harness.run_steps(4);
    assert!(harness.state().test_site_manager_open());
    harness
}

fn manager_rect(harness: &App) -> egui::Rect {
    harness.get_by_role_and_label(Role::Window, "사이트 관리").rect()
}

/// Where the row of site or folder `name` is in the site manager's tree.
fn tree_row(harness: &App, name: &str) -> egui::Pos2 {
    let window = harness.get_by_role_and_label(Role::Window, "사이트 관리");
    let row = window.query_all_by_label(name).next().unwrap_or_else(|| panic!("no row {name:?} in the site manager"));
    row.rect().center()
}

/// Below the last row of the tree: the top level.
fn below_tree(harness: &App) -> egui::Pos2 {
    let window = manager_rect(harness);
    let search = site_fields(harness)[0].rect();
    egui::pos2(search.center().x, window.max.y - 80.0)
}

/// Presses at `from`, moves the pointer to `to` in steps (a frame each) and lets go there.
fn drag(harness: &mut App, from: egui::Pos2, to: egui::Pos2) {
    harness.hover_at(from);
    harness.run_steps(2);
    harness.drag_at(from);
    harness.run_steps(2);
    for i in 1..=8 {
        harness.hover_at(from + (to - from) * (i as f32 / 8.0));
        harness.run_steps(1);
    }
    harness.run_steps(2);
    harness.drop_at(to);
    harness.run_steps(4);
}

fn folder_of(harness: &App, name: &str) -> String {
    let store = harness.state().test_store();
    store.profiles().iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no site {name:?}")).folder.clone()
}

fn folders_of(harness: &App) -> Vec<String> {
    harness.state().test_store().folders()
}

#[test]
fn tc01_dragging_a_site_onto_a_folder_moves_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영")], &["운영", "개발"]);
    let (from, to) = (tree_row(&harness, "웹서버"), tree_row(&harness, "개발"));
    drag(&mut harness, from, to);
    assert_eq!(folder_of(&harness, "웹서버"), "개발");
    assert!(std::fs::read_to_string(dir.path().join("sessions.toml")).unwrap().contains("folder = \"개발\""), "saved to disk");
}

#[test]
fn tc02_dragging_a_folder_moves_what_is_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영"), ("DB", "운영/서울")], &["운영", "운영/서울", "보관"]);
    let (from, to) = (tree_row(&harness, "운영"), tree_row(&harness, "보관"));
    drag(&mut harness, from, to);
    assert_eq!(folder_of(&harness, "웹서버"), "보관/운영");
    assert_eq!(folder_of(&harness, "DB"), "보관/운영/서울");
    let folders = folders_of(&harness);
    assert!(folders.contains(&"보관/운영/서울".to_owned()) && !folders.contains(&"운영".to_owned()), "{folders:?}");
}

#[test]
fn tc03_dragging_a_site_below_the_tree_moves_it_to_the_top_level() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영/서울")], &["운영", "운영/서울"]);
    let (from, to) = (tree_row(&harness, "웹서버"), below_tree(&harness));
    drag(&mut harness, from, to);
    assert_eq!(folder_of(&harness, "웹서버"), "");
}

#[test]
fn tc04_a_folder_cannot_go_into_its_own_subfolder() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("DB", "운영/서울")], &["운영", "운영/서울"]);
    let before = folders_of(&harness);
    let (from, to) = (tree_row(&harness, "운영"), tree_row(&harness, "서울"));
    drag(&mut harness, from, to);
    assert_eq!(folders_of(&harness), before);
    assert_eq!(folder_of(&harness, "DB"), "운영/서울");
}

#[test]
fn tc05_a_folder_is_not_merged_into_a_same_named_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("A", "운영/웹"), ("B", "개발/웹")], &["운영", "운영/웹", "개발", "개발/웹"]);
    let before = folders_of(&harness);
    // The first "웹" row is 개발/웹 (folders are sorted by name: 개발 before 운영).
    let window = harness.get_by_role_and_label(Role::Window, "사이트 관리");
    let webs: Vec<egui::Pos2> = window.query_all_by_label("웹").map(|n| n.rect().center()).collect();
    assert_eq!(webs.len(), 2);
    let to = tree_row(&harness, "개발");
    drag(&mut harness, webs[1], to);
    assert_eq!(folders_of(&harness), before);
    assert_eq!((folder_of(&harness, "A"), folder_of(&harness, "B")), ("운영/웹".to_owned(), "개발/웹".to_owned()));
}

#[test]
fn tc06_dropping_a_site_on_its_own_folder_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영")], &["운영"]);
    let saved = std::fs::read_to_string(dir.path().join("sessions.toml")).unwrap();
    let (from, to) = (tree_row(&harness, "웹서버"), tree_row(&harness, "운영"));
    drag(&mut harness, from, to);
    assert_eq!(folder_of(&harness, "웹서버"), "운영");
    assert_eq!(std::fs::read_to_string(dir.path().join("sessions.toml")).unwrap(), saved, "not written again");
}

#[test]
fn tc07_a_site_with_unsaved_edits_cannot_be_dragged() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영")], &["운영", "개발"]);
    let row = tree_row(&harness, "웹서버");
    click_at(&mut harness, row);
    let fields = site_fields(&harness);
    type_into(&harness, &fields[4], "changed.test");
    harness.run_steps(2);
    let (from, to) = (tree_row(&harness, "웹서버"), tree_row(&harness, "개발"));
    drag(&mut harness, from, to);
    assert_eq!(folder_of(&harness, "웹서버"), "운영", "the site being edited stays");
    assert!(!has_button(&harness, "저장 안 함"), "no unsaved-changes question");
    assert_eq!(site_fields(&harness)[4].accesskit_node().value().as_deref(), Some("changed.test"), "the edit is kept");
}

#[test]
fn tc08_clicking_a_site_still_selects_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영"), ("DB", "")], &["운영"]);
    let row = tree_row(&harness, "웹서버");
    click_at(&mut harness, row);
    assert_eq!(site_fields(&harness)[1].accesskit_node().value().as_deref(), Some("웹서버"));
    let row = tree_row(&harness, "DB");
    click_at(&mut harness, row);
    assert_eq!(site_fields(&harness)[1].accesskit_node().value().as_deref(), Some("DB"));
}

/// The manager fills the content area (within its frame's margin).
fn fills(harness: &App) {
    let (rect, content) = (manager_rect(harness), harness.ctx.content_rect());
    assert!(content.expand(1.0).contains_rect(rect), "{rect:?} fits {content:?}");
    assert!(rect.width() > content.width() - 40.0 && rect.height() > content.height() - 40.0, "{rect:?} fills {content:?}");
}

#[test]
fn tc09_full_size_follows_the_main_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "")], &[]);
    click(&mut harness, "최대화");
    fills(&harness);
    harness.set_size(egui::vec2(1600.0, 1000.0));
    harness.run_steps(4);
    fills(&harness);
    harness.set_size(egui::vec2(1100.0, 720.0));
    harness.run_steps(4);
    fills(&harness);
}

#[test]
fn tc10_restoring_brings_back_the_size_in_the_middle() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "")], &[]);
    let normal = manager_rect(&harness);
    click(&mut harness, "최대화");
    assert!(harness.state().test_site_manager_maximized());
    click(&mut harness, "이전 크기로");
    assert!(!harness.state().test_site_manager_maximized());
    let rect = manager_rect(&harness);
    assert_eq!(rect.size(), normal.size());
    let center = harness.ctx.content_rect().center();
    assert!((rect.center() - center).length() < 2.0, "{rect:?} centered on {center:?}");
}

#[test]
fn tc11_grid_view_fills_too() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영")], &["운영"]);
    harness.get_by_role_and_label(Role::Window, "사이트 관리").query_all_by_label("그리드").next().expect("the grid toggle").click();
    harness.run_steps(3);
    click(&mut harness, "최대화");
    fills(&harness);
}

#[test]
fn tc12_escape_closes_the_full_size_manager() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "")], &[]);
    click(&mut harness, "최대화");
    press(&mut harness, egui::Key::Escape);
    press(&mut harness, egui::Key::Escape);
    assert!(!harness.state().test_site_manager_open());
}

#[test]
fn tc13_drag_and_drop_works_at_full_size() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영")], &["운영", "개발"]);
    click(&mut harness, "최대화");
    let (from, to) = (tree_row(&harness, "웹서버"), tree_row(&harness, "개발"));
    drag(&mut harness, from, to);
    assert_eq!(folder_of(&harness, "웹서버"), "개발");
    let (from, to) = (tree_row(&harness, "웹서버"), below_tree(&harness));
    drag(&mut harness, from, to);
    assert_eq!(folder_of(&harness, "웹서버"), "");
}

// --- #292: the maximize button in the title bar, and resizing the site manager by its edges ---

fn close_window_button(harness: &App) -> egui::Rect {
    harness.get_by_role_and_label(Role::Window, "사이트 관리").get_by_label("Close window").rect()
}

/// Drags the manager's bottom-right corner by `by`.
fn drag_corner(harness: &mut App, by: egui::Vec2) {
    let corner = manager_rect(harness).max - egui::vec2(2.0, 2.0);
    drag(harness, corner, corner + by);
}

/// The width of the site list column: from the window's left edge to the end of its search field.
fn list_width(harness: &App) -> f32 {
    site_fields(harness)[0].rect().max.x - manager_rect(harness).min.x
}

#[test]
fn tc14_the_maximize_button_is_left_of_the_close_button() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "")], &[]);
    for name in ["최대화", "이전 크기로"] {
        let window = manager_rect(&harness);
        let (max, close) = (button(&harness, name).rect(), close_window_button(&harness));
        assert!((max.center().y - close.center().y).abs() < 1.0, "{name}: on the close button's row: {max:?} {close:?}");
        assert!(max.max.x <= close.min.x && close.min.x - max.max.x < 16.0, "{name}: just left of close: {max:?} {close:?}");
        assert!(max.min.y < window.min.y + 40.0, "{name}: in the title bar: {max:?} of {window:?}");
        assert_eq!(harness.query_all_by_role(Role::Button).filter(|n| label(n) == name).count(), 1, "only in the title bar");
        click(&mut harness, name);
    }
    assert!(!harness.state().test_site_manager_maximized());
}

#[test]
fn tc15_dragging_the_corner_resizes_the_window_and_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "")], &[]);
    let (before, list) = (manager_rect(&harness), list_width(&harness));
    drag_corner(&mut harness, egui::vec2(150.0, 100.0));
    let after = manager_rect(&harness);
    assert!((after.width() - before.width() - 150.0).abs() < 4.0, "wider: {before:?} -> {after:?}");
    assert!((after.height() - before.height() - 100.0).abs() < 4.0, "taller: {before:?} -> {after:?}");
    assert!((list_width(&harness) - list - 150.0).abs() < 4.0, "the list takes the width");
    settles(&mut harness, "the resized manager", manager_rect);
}

#[test]
fn tc16_the_window_has_a_smallest_size() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "")], &[]);
    drag_corner(&mut harness, egui::vec2(-600.0, -400.0));
    let small = manager_rect(&harness);
    assert!(small.width() >= 200.0 + 540.0 && small.height() >= 300.0, "{small:?}");
    assert!(list_width(&harness) >= 200.0, "the list keeps its room: {}", list_width(&harness));
    settles(&mut harness, "the smallest manager", manager_rect);
}

#[test]
fn tc17_restoring_brings_back_the_resized_size() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "")], &[]);
    drag_corner(&mut harness, egui::vec2(120.0, 80.0));
    let resized = manager_rect(&harness).size();
    click(&mut harness, "최대화");
    fills(&harness);
    click(&mut harness, "이전 크기로");
    assert_eq!(manager_rect(&harness).size(), resized);
    settles(&mut harness, "the restored manager", manager_rect);
}

#[test]
fn tc18_a_maximized_window_cannot_be_resized() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "")], &[]);
    click(&mut harness, "최대화");
    let full = manager_rect(&harness);
    drag_corner(&mut harness, egui::vec2(-200.0, -150.0));
    assert_eq!(manager_rect(&harness), full);
    assert!(harness.state().test_site_manager_maximized());
}

#[test]
fn tc19_dragging_the_title_moves_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "")], &[]);
    let before = manager_rect(&harness);
    let title = egui::pos2(before.min.x + 60.0, button(&harness, "최대화").rect().center().y);
    drag(&mut harness, title, title + egui::vec2(-80.0, 40.0));
    let after = manager_rect(&harness);
    assert!(((after.min - before.min) - egui::vec2(-80.0, 40.0)).length() < 4.0, "moved: {before:?} -> {after:?}");
    assert_eq!(after.size(), before.size());
    assert!(!harness.state().test_site_manager_maximized(), "not taken as a click on the button");
}

#[test]
fn tc20_switching_to_the_grid_keeps_the_size() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영")], &["운영"]);
    let before = manager_rect(&harness);
    harness.get_by_role_and_label(Role::Window, "사이트 관리").query_all_by_label("그리드").next().expect("the grid toggle").click();
    harness.run_steps(3);
    settles(&mut harness, "the manager in the grid view", manager_rect);
    assert_eq!(manager_rect(&harness).size(), before.size());
}

// --- #293: adding a site to a folder ---

/// The site manager's own button `text` (the start screen has some of the same name).
fn manager_button(harness: &mut App, text: &str) {
    harness.get_by_role_and_label(Role::Window, "사이트 관리").query_all_by_role(Role::Button).find(|n| label(n) == text).unwrap().click();
    harness.run_steps(4);
}

/// The site list's row `name`, if it is drawn in the list column (not the form's title) and
/// visible in it (not scrolled away or in a closed folder).
fn list_row(harness: &App, name: &str) -> Option<egui::Rect> {
    let search = site_fields(harness)[0].rect();
    let window = manager_rect(harness);
    let rows: Vec<egui::Rect> =
        harness.get_by_role_and_label(Role::Window, "사이트 관리").query_all_by_label(name).map(|n| n.rect()).collect();
    rows.into_iter().find(|r| r.min.x < search.max.x && r.min.y > search.max.y && r.max.y < window.max.y - 30.0)
}

/// A double click at `pos`. The harness presses and releases in frames of 0.25 s, so two clicks
/// are 0.5 s apart: longer than egui's double-click delay, which is lengthened for it.
fn double_click_at(harness: &mut App, pos: egui::Pos2) {
    harness.ctx.options_mut(|o| o.input_options.max_double_click_delay = 1.0);
    harness.hover_at(pos);
    harness.step();
    for _ in 0..2 {
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        harness.step();
    }
    harness.ctx.options_mut(|o| o.input_options.max_double_click_delay = 0.3);
    harness.run_steps(20);
}

fn highlighted(harness: &App, name: &str) -> bool {
    let window = harness.get_by_role_and_label(Role::Window, "사이트 관리");
    window.query_all_by_label(name).any(|n| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True))
}

fn new_site_folder(harness: &App) -> String {
    site_fields(harness)[2].accesskit_node().value().unwrap_or_default()
}

/// Fills in the new site's name, host and user, and saves it.
fn save_new_site(harness: &mut App, name: &str) {
    let fields = site_fields(harness);
    type_into(harness, &fields[1], name);
    type_into(harness, &fields[4], "10.0.0.9");
    type_into(harness, &fields[6], "ops");
    harness.run_steps(2);
    click(harness, "저장");
}

#[test]
fn tc21_clicking_a_folder_selects_it_without_closing_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영")], &["운영"]);
    let row = tree_row(&harness, "운영");
    click_at(&mut harness, row);
    assert!(highlighted(&harness, "운영"), "the folder shows selected");
    assert!(list_row(&harness, "웹서버").is_some(), "and stays open");
    // A double click opens or closes it.
    let row = tree_row(&harness, "운영");
    double_click_at(&mut harness, row);
    assert!(list_row(&harness, "웹서버").is_none(), "closed by a double click");
    double_click_at(&mut harness, row);
    assert!(list_row(&harness, "웹서버").is_some(), "opened again");
}

#[test]
fn tc22_a_new_site_goes_in_the_folder_of_the_site_selected_last() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영"), ("빌드", "개발")], &["운영", "개발"]);
    let row = tree_row(&harness, "운영");
    click_at(&mut harness, row);
    let row = tree_row(&harness, "빌드");
    click_at(&mut harness, row);
    assert!(!highlighted(&harness, "운영") && highlighted(&harness, "빌드"), "only what was selected last is highlighted");
    manager_button(&mut harness, "새 사이트");
    assert_eq!(new_site_folder(&harness), "개발");
}

#[test]
fn tc23_a_new_site_goes_in_the_folder_selected_last() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영"), ("빌드", "개발")], &["운영", "개발"]);
    let row = tree_row(&harness, "빌드");
    click_at(&mut harness, row);
    let row = tree_row(&harness, "운영");
    click_at(&mut harness, row);
    assert!(highlighted(&harness, "운영") && !highlighted(&harness, "빌드"));
    manager_button(&mut harness, "새 사이트");
    assert_eq!(new_site_folder(&harness), "운영");
}

#[test]
fn tc24_the_new_site_row_is_in_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영"), ("빌드", "개발")], &["운영", "개발"]);
    let row = tree_row(&harness, "운영");
    click_at(&mut harness, row);
    manager_button(&mut harness, "새 사이트");
    let new_row = list_row(&harness, "새 사이트").expect("the new site's row in the list");
    let (folder, site) = (tree_row(&harness, "운영"), list_row(&harness, "웹서버").unwrap());
    assert!(new_row.center().y > folder.y && new_row.center().y < site.center().y, "under 운영, before its sites: {new_row:?}");
    let folder_name = harness.get_by_role_and_label(Role::Window, "사이트 관리").query_all_by_label("운영").next().unwrap().rect();
    assert!((new_row.min.x - folder_name.min.x).abs() < 4.0 && new_row.min.x < site.min.x, "indented as the folder's sites: {new_row:?}");
    // Typing another folder into the form moves the row there.
    let fields = site_fields(&harness);
    type_into(&harness, &fields[2], "개발");
    harness.run_steps(3);
    let new_row = list_row(&harness, "새 사이트").unwrap();
    assert!(new_row.center().y > tree_row(&harness, "개발").y && new_row.center().y < list_row(&harness, "빌드").unwrap().center().y);
}

#[test]
fn tc25_a_closed_folder_opens_for_its_new_site_and_shows_it_saved() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영")], &["운영"]);
    let row = tree_row(&harness, "운영");
    double_click_at(&mut harness, row);
    assert!(list_row(&harness, "웹서버").is_none(), "closed");
    manager_button(&mut harness, "새 사이트");
    harness.run_steps(20);
    assert_eq!(new_site_folder(&harness), "운영");
    assert!(list_row(&harness, "새 사이트").is_some() && list_row(&harness, "웹서버").is_some(), "opened for the new site");
    save_new_site(&mut harness, "신규서버");
    harness.run_steps(20);
    assert_eq!(folder_of(&harness, "신규서버"), "운영");
    assert!(list_row(&harness, "신규서버").is_some(), "the saved site is in the list");
    assert!(highlighted(&harness, "신규서버"), "and selected");
}

#[test]
fn tc26_the_saved_site_is_scrolled_into_view() {
    let dir = tempfile::tempdir().unwrap();
    let names: Vec<String> = (0..60).map(|i| format!("서버{i:02}")).collect();
    let mut sites: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "가")).collect();
    sites.push(("마지막", "하"));
    let mut harness = site_manager_with(dir.path(), &sites, &["가", "하"]);
    // The context menu of the last folder, scrolled down to.
    harness.get_by_role_and_label(Role::Window, "사이트 관리").get_by_label("하").scroll_to_me();
    harness.run_steps(4);
    let row = tree_row(&harness, "하");
    click_at(&mut harness, row);
    // Scroll back up, then add a site to 하 from the toolbar.
    harness.get_by_role_and_label(Role::Window, "사이트 관리").get_by_label("서버00").scroll_to_me();
    harness.run_steps(4);
    assert!(list_row(&harness, "마지막").is_none(), "scrolled away");
    manager_button(&mut harness, "새 사이트");
    harness.run_steps(20);
    assert!(list_row(&harness, "새 사이트").is_some(), "scrolled to the new site's row");
    save_new_site(&mut harness, "추가서버");
    harness.run_steps(20);
    assert!(list_row(&harness, "추가서버").is_some(), "scrolled to the saved site");
}

#[test]
fn tc27_the_new_site_button_says_where_it_goes() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영")], &["운영"]);
    let tooltip = |harness: &mut App, text: &str| {
        let button = harness
            .get_by_role_and_label(Role::Window, "사이트 관리")
            .query_all_by_role(Role::Button)
            .find(|n| label(n) == "새 사이트")
            .unwrap()
            .rect();
        harness.hover_at(button.center());
        harness.run_steps(10);
        let shown = has_label_text(harness, text);
        harness.remove_cursor();
        harness.run_steps(3);
        shown
    };
    assert!(tooltip(&mut harness, "최상위에 새 사이트"));
    let row = tree_row(&harness, "운영");
    click_at(&mut harness, row);
    assert!(tooltip(&mut harness, "운영에 새 사이트"));
}

#[test]
fn tc28_the_grid_ignores_a_folder_selected_in_the_tree() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("웹서버", "운영"), ("빌드", "개발")], &["운영", "개발"]);
    let row = tree_row(&harness, "운영");
    click_at(&mut harness, row);
    harness.get_by_role_and_label(Role::Window, "사이트 관리").query_all_by_label("그리드").next().unwrap().click();
    harness.run_steps(3);
    manager_button(&mut harness, "새 사이트");
    assert_eq!(new_site_folder(&harness), "", "no site selected: the top level");
    assert!(list_row(&harness, "새 사이트").is_some(), "the new site's row at the top of the grid");
}

// --- Arranging the sites of a folder by drag and drop ---

/// The names of the sites from top to bottom, as the site manager's tree shows them.
fn rows_in_order(harness: &App, names: &[&str]) -> Vec<String> {
    let mut rows: Vec<(f32, String)> = names.iter().map(|n| (tree_row(harness, n).y, (*n).to_owned())).collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, n)| n).collect()
}

#[test]
fn tc29_dragging_between_sites_puts_the_site_there() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("가", "운영"), ("나", "운영"), ("다", "운영"), ("라", "")], &["운영"]);
    let names = ["가", "나", "다"];
    assert_eq!(rows_in_order(&harness, &names), names);
    // The upper half of a row: before it. Right of the name counts too.
    let (from, to) = (tree_row(&harness, "다"), tree_row(&harness, "가") + egui::vec2(60.0, -5.0));
    drag(&mut harness, from, to);
    assert_eq!(rows_in_order(&harness, &names), ["다", "가", "나"]);
    // The lower half of the last row: after it.
    let (from, to) = (tree_row(&harness, "다"), tree_row(&harness, "나") + egui::vec2(0.0, 5.0));
    drag(&mut harness, from, to);
    assert_eq!(rows_in_order(&harness, &names), names);
    // Into another folder, at that place.
    let (from, to) = (tree_row(&harness, "라"), tree_row(&harness, "나") + egui::vec2(0.0, -5.0));
    drag(&mut harness, from, to);
    assert_eq!(folder_of(&harness, "라"), "운영");
    assert_eq!(rows_in_order(&harness, &["가", "나", "다", "라"]), ["가", "라", "나", "다"]);
}

#[test]
fn tc30_sites_are_not_arranged_while_searching() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = site_manager_with(dir.path(), &[("web1", ""), ("web2", "")], &[]);
    type_into(&harness, &site_fields(&harness)[0], "web");
    harness.run_steps(3);
    let saved = std::fs::read_to_string(dir.path().join("sessions.toml")).unwrap();
    let (from, to) = (tree_row(&harness, "web2"), tree_row(&harness, "web1") + egui::vec2(0.0, -5.0));
    drag(&mut harness, from, to);
    assert_eq!(std::fs::read_to_string(dir.path().join("sessions.toml")).unwrap(), saved);
}
