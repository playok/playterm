use std::io;
use std::path::{Path, PathBuf};

use playterm_term::Charset;
use playterm_types::{ForwardRule, KeepAlive, PasteDelay, Protocol, RdpSettings, SerialSettings};
use serde::{Deserialize, Serialize};

use crate::fsutil::{random_id, write_atomic};

/// Per-session output logging.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogSettings {
    /// Start logging automatically when the session connects.
    pub auto: bool,
    /// Raw bytes instead of cleaned-up text.
    pub raw: bool,
    /// Prefix text log lines with the time.
    pub timestamps: bool,
    /// Folder for log files; empty = the default log folder.
    pub dir: String,
}

/// One step of an automatic login: when a line ends with `expect`, type `send` and Enter.
/// `send` may contain `{user}` and `{password}` (the site's saved password).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoginStep {
    pub expect: String,
    pub send: String,
}

/// Answers to login prompts (Telnet and serial consoles, or commands after an SSH login).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoLogin {
    pub enabled: bool,
    #[serde(rename = "step")]
    pub steps: Vec<LoginStep>,
}

impl AutoLogin {
    /// The usual Unix/network-device login: user name, then password.
    pub fn standard_steps() -> Vec<LoginStep> {
        vec![
            LoginStep { expect: "login:".into(), send: "{user}".into() },
            LoginStep { expect: "Password:".into(), send: "{password}".into() },
        ]
    }

    /// Whether some step types the saved password.
    pub fn uses_password(&self) -> bool {
        self.enabled && self.steps.iter().any(|s| s.send.contains("{password}"))
    }
}

/// Color that marks a site's tabs (e.g. red for production).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabColor {
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Purple,
    Pink,
    Gray,
}

impl TabColor {
    pub const ALL: [TabColor; 9] = [
        TabColor::Red,
        TabColor::Orange,
        TabColor::Yellow,
        TabColor::Green,
        TabColor::Teal,
        TabColor::Blue,
        TabColor::Purple,
        TabColor::Pink,
        TabColor::Gray,
    ];

    /// The color, readable on both the light and the dark theme.
    pub fn rgb(self) -> [u8; 3] {
        match self {
            TabColor::Red => [220, 60, 60],
            TabColor::Orange => [235, 130, 30],
            TabColor::Yellow => [215, 180, 20],
            TabColor::Green => [50, 170, 80],
            TabColor::Teal => [20, 160, 160],
            TabColor::Blue => [50, 120, 230],
            TabColor::Purple => [150, 90, 210],
            TabColor::Pink => [220, 80, 160],
            TabColor::Gray => [130, 130, 130],
        }
    }

    pub fn name(self) -> &'static str {
        use playterm_i18n::t;
        match self {
            TabColor::Red => t!("profiles.red"),
            TabColor::Orange => t!("profiles.orange"),
            TabColor::Yellow => t!("profiles.yellow"),
            TabColor::Green => t!("profiles.green"),
            TabColor::Teal => t!("profiles.teal"),
            TabColor::Blue => t!("profiles.blue"),
            TabColor::Purple => t!("profiles.purple"),
            TabColor::Pink => t!("profiles.pink"),
            TabColor::Gray => t!("profiles.gray"),
        }
    }
}

/// A saved connection. The password field lives in [`crate::Vault`]; automatic-login
/// literals are plain text, so credentials in steps must use `{password}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionProfile {
    pub id: String,
    pub name: String,
    /// Group shown in the session list; empty for top level.
    pub folder: String,
    /// Place among the sites of its folder once these were arranged by hand; see [`Self::list_key`].
    /// Kept by [`ProfileStore`]: saving a site does not change it.
    pub order: Option<u32>,
    pub protocol: Protocol,
    pub host: String,
    pub proxy: String,
    pub proxy_username: String,
    pub proxy_remote_dns: bool,
    pub port: u16,
    pub username: String,
    pub charset: Charset,
    pub term_type: String,
    /// Whether the password for this profile is kept in the vault.
    pub save_password: bool,
    /// Private key file (OpenSSH or PuTTY .ppk); empty for none. `~` expands to the home dir.
    pub identity_file: String,
    /// Optional OpenSSH user certificate; empty discovers `<identity_file>-cert.pub`.
    pub certificate_file: String,
    /// Allow the remote shell to use the local SSH agent. Opt-in per site.
    pub agent_forwarding: bool,
    /// Offer keys from a running SSH agent (Pageant, Windows OpenSSH agent).
    pub use_agent: bool,
    /// Append SHA-1 KEX/MAC and AES-CBC for this site's older SSH equipment only.
    pub ssh_legacy_algorithms: bool,
    /// Port forwardings started with the session.
    #[serde(rename = "forward")]
    pub forwards: Vec<ForwardRule>,
    /// Line settings for serial sessions.
    pub serial: SerialSettings,
    pub log: LogSettings,
    pub auto_login: AutoLogin,
    /// Keeps the connection from timing out while idle.
    pub keepalive: KeepAlive,
    /// Sends pasted text a line or a byte at a time (network equipment consoles).
    #[serde(skip_serializing_if = "PasteDelay::is_off")]
    pub paste_delay: PasteDelay,
    /// Color of the site's tabs; `None` for the usual look.
    pub tab_color: Option<TabColor>,
    /// A short word shown with the site's tabs, its connection line and the window title
    /// ("운영", "PROD"); empty for none.
    pub tab_label: String,
    /// SSH: the jump host (bastion) to go through: a saved site's name, or `user@host:port`;
    /// empty for a direct connection.
    pub jump_host: String,
    /// SSH: X11 forwarding (`ssh -X`), to `x11_display` (empty: this PC's DISPLAY, else
    /// `localhost:0.0`).
    pub x11_forwarding: bool,
    pub x11_display: String,
    /// Trusted X11 forwarding (`ssh -Y`): the server's X programs get the whole display,
    /// keyboard included. Off: an untrusted cookie, or no X connections when none can be made.
    pub x11_trusted: bool,
    /// A macro (by name, Tools → Macros) run once connected and logged in; empty: none.
    pub after_connect_macro: String,
    /// Options for RDP sites.
    pub rdp: RdpSettings,
}

impl Default for SessionProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            folder: String::new(),
            order: None,
            protocol: Protocol::Ssh,
            host: String::new(),
            proxy: String::new(),
            proxy_username: String::new(),
            proxy_remote_dns: true,
            port: Protocol::Ssh.default_port(),
            username: String::new(),
            charset: Charset::Auto,
            term_type: "xterm-256color".into(),
            save_password: false,
            identity_file: String::new(),
            certificate_file: String::new(),
            agent_forwarding: false,
            use_agent: true,
            ssh_legacy_algorithms: false,
            forwards: Vec::new(),
            serial: SerialSettings::default(),
            log: LogSettings::default(),
            auto_login: AutoLogin::default(),
            keepalive: KeepAlive::default(),
            paste_delay: PasteDelay::default(),
            tab_color: None,
            tab_label: String::new(),
            jump_host: String::new(),
            x11_forwarding: false,
            x11_display: String::new(),
            x11_trusted: false,
            after_connect_macro: String::new(),
            rdp: RdpSettings::default(),
        }
    }
}

impl SessionProfile {
    pub fn new() -> io::Result<Self> {
        Ok(Self { id: random_id()?, ..Self::default() })
    }

    /// Defaults are unidentified drafts. Report entropy errors before using their identity.
    pub fn ensure_id(&mut self) -> io::Result<()> {
        if self.id.is_empty() {
            self.id = random_id()?;
        }
        Ok(())
    }

    /// Name to show in lists: the explicit name, or `user@host`.
    pub fn display_name(&self) -> String {
        if !self.name.trim().is_empty() {
            self.name.clone()
        } else if self.protocol == Protocol::Serial {
            self.serial.port.clone()
        } else if self.username.is_empty() {
            self.host.clone()
        } else {
            format!("{}@{}", self.username, self.host)
        }
    }

    /// Sorts the sites of a folder for lists: those arranged by hand first, in that order, then
    /// the others by name.
    pub fn list_key(&self) -> (u32, String) {
        (self.order.unwrap_or(u32::MAX), self.display_name().to_lowercase())
    }

    /// The profile as TOML. Automatic-login literals are included as plain text.
    pub fn to_toml(&self) -> Result<String, String> {
        toml::to_string(self).map_err(|e| e.to_string())
    }

    pub fn from_toml(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    /// A copy with a fresh id, for "duplicate".
    pub fn duplicate(&self) -> io::Result<Self> {
        Ok(Self { id: random_id()?, name: playterm_i18n::tr!("profiles.copy", arg0 = self.display_name()), ..self.clone() })
    }
}

/// How the sessions of a template are placed when it is opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TemplateLayout {
    /// Tabs of one group.
    #[default]
    Tabs,
    /// Side by side.
    Columns,
    /// One above the other.
    Rows,
    Grid,
}

impl TemplateLayout {
    pub const ALL: [Self; 4] = [Self::Tabs, Self::Columns, Self::Rows, Self::Grid];

    pub fn label(self) -> &'static str {
        use playterm_i18n::t;
        match self {
            Self::Tabs => t!("profiles.as_tabs"),
            Self::Columns => t!("profiles.side_by_side"),
            Self::Rows => t!("profiles.stacked"),
            Self::Grid => t!("profiles.grid"),
        }
    }
}

/// Sites opened together, under a name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteTemplate {
    pub id: String,
    pub name: String,
    /// Site ids, in opening order.
    pub sites: Vec<String>,
    pub layout: TemplateLayout,
}

impl Default for SiteTemplate {
    fn default() -> Self {
        Self { id: String::new(), name: String::new(), sites: Vec::new(), layout: TemplateLayout::Tabs }
    }
}

impl SiteTemplate {
    pub fn new() -> io::Result<Self> {
        Ok(Self { id: random_id()?, ..Self::default() })
    }

    pub fn ensure_id(&mut self) -> io::Result<()> {
        if self.id.is_empty() {
            self.id = random_id()?;
        }
        Ok(())
    }
}

/// `" a / b//c "` -> `"a/b/c"`: a folder path, with `/` between the levels ("" = top level).
pub fn normalize_folder(path: &str) -> String {
    path.split('/').map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/")
}

/// The folder that contains folder `path` ("" for a folder at the top level).
pub fn parent_folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

/// The last level of folder `path`: its name.
pub fn folder_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// Whether folder `path` is `folder` or inside it.
fn in_folder(path: &str, folder: &str) -> bool {
    path == folder || path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

/// `path` with its part `from` (a folder it is in) replaced by `to`.
fn moved(path: &str, from: &str, to: &str) -> String {
    let rest = path.strip_prefix(from).unwrap_or(path).trim_start_matches('/');
    normalize_folder(&format!("{to}/{rest}"))
}

#[derive(Default, Serialize, Deserialize)]
struct ProfileFile {
    /// Folders that exist on their own (also empty ones); folders of sites exist anyway.
    #[serde(default, rename = "folders", skip_serializing_if = "Vec::is_empty")]
    folders: Vec<String>,
    #[serde(default, rename = "session")]
    sessions: Vec<SessionProfile>,
    #[serde(default, rename = "template", skip_serializing_if = "Vec::is_empty")]
    templates: Vec<SiteTemplate>,
}

/// The `sessions.toml` file: the sites and the templates that open several of them.
pub struct ProfileStore {
    path: PathBuf,
    profiles: Vec<SessionProfile>,
    templates: Vec<SiteTemplate>,
    /// Folders made with "New folder" (see [`ProfileStore::folders`]).
    folders: Vec<String>,
}

impl ProfileStore {
    /// Loads profiles from `path`; a missing file is an empty store.
    pub fn load(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        match crate::fsutil::lock_config(&path) {
            Ok(_lock) => Self::load_locked(path),
            Err(e) if matches!(e.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem) => {
                Self::load_inner(path, false)
            }
            Err(e) => Err(e),
        }
    }

    /// Rechecks a malformed file under the writer lock before moving it aside.
    /// A concurrent repair is loaded instead. Failure leaves the source untouched.
    pub fn recover_invalid(path: impl Into<PathBuf>) -> io::Result<(Self, Option<PathBuf>)> {
        let path = path.into();
        let _lock = crate::fsutil::lock_config(&path)?;
        match Self::load_locked(path.clone()) {
            Ok(store) => Ok((store, None)),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                let mut name = path.as_os_str().to_owned();
                name.push(format!(".{}.broken", crate::fsutil::random_id()?));
                let backup = PathBuf::from(name);
                std::fs::rename(&path, &backup)?;
                Ok((Self::empty(path), Some(backup)))
            }
            Err(e) => Err(e),
        }
    }

    fn load_locked(path: PathBuf) -> io::Result<Self> {
        Self::load_inner(path, true)
    }

    fn load_inner(path: PathBuf, persist_ids: bool) -> io::Result<Self> {
        let file = match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str::<ProfileFile>(&text)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => ProfileFile::default(),
            Err(e) => return Err(e),
        };
        let folders = file.folders.iter().map(|f| normalize_folder(f)).filter(|f| !f.is_empty()).collect();
        let needs_ids = file.sessions.iter().any(|p| p.id.is_empty()) || file.templates.iter().any(|t| t.id.is_empty());
        let mut profiles = file.sessions;
        for p in &mut profiles {
            p.ensure_id()?;
            p.folder = normalize_folder(&p.folder);
        }
        let mut templates = file.templates;
        for template in &mut templates {
            template.ensure_id()?;
        }
        let store = Self { path, profiles, templates, folders };
        // Assign legacy IDs once under the lock so other processes see the same IDs.
        if needs_ids && persist_ids {
            store.save()?;
        }
        Ok(store)
    }

    /// An empty store that will be written to `path` on the first change.
    pub fn empty(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), profiles: Vec::new(), templates: Vec::new(), folders: Vec::new() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn profiles(&self) -> &[SessionProfile] {
        &self.profiles
    }

    pub fn get(&self, id: &str) -> Option<&SessionProfile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    /// Inserts or replaces (by id) and saves.
    pub fn upsert(&mut self, profile: SessionProfile) -> io::Result<()> {
        self.update(|store| store.upsert_in_memory(profile))
    }

    fn upsert_in_memory(&mut self, mut profile: SessionProfile) -> io::Result<()> {
        if profile.id.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "The site has no identifier; create it with SessionProfile::new"));
        }
        profile.folder = normalize_folder(&profile.folder);
        // The place in the list belongs to the store: an editor's copy may be older than it, and
        // it means nothing in another folder.
        profile.order = self.get(&profile.id).filter(|p| p.folder == profile.folder).and_then(|p| p.order);
        match self.profiles.iter_mut().find(|p| p.id == profile.id) {
            Some(existing) => *existing = profile,
            None => self.profiles.push(profile),
        }
        Ok(())
    }

    /// Removes a site (from the templates too) and saves.
    pub fn remove(&mut self, id: &str) -> io::Result<()> {
        self.update(|store| store.remove_in_memory(id))
    }

    fn remove_in_memory(&mut self, id: &str) -> io::Result<()> {
        self.profiles.retain(|p| p.id != id);
        for template in &mut self.templates {
            template.sites.retain(|s| s != id);
        }
        Ok(())
    }

    pub fn templates(&self) -> &[SiteTemplate] {
        &self.templates
    }

    pub fn template(&self, id: &str) -> Option<&SiteTemplate> {
        self.templates.iter().find(|t| t.id == id)
    }

    /// Inserts or replaces (by id) a template and saves.
    pub fn upsert_template(&mut self, template: SiteTemplate) -> io::Result<()> {
        self.update(|store| store.upsert_template_in_memory(template))
    }

    fn upsert_template_in_memory(&mut self, template: SiteTemplate) -> io::Result<()> {
        if template.id.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "The template has no identifier; create it with SiteTemplate::new"));
        }
        match self.templates.iter_mut().find(|t| t.id == template.id) {
            Some(existing) => *existing = template,
            None => self.templates.push(template),
        }
        Ok(())
    }

    pub fn remove_template(&mut self, id: &str) -> io::Result<()> {
        self.update(|store| store.remove_template_in_memory(id))
    }

    fn remove_template_in_memory(&mut self, id: &str) -> io::Result<()> {
        self.templates.retain(|t| t.id != id);
        Ok(())
    }

    /// Every folder path, sorted, the top level ("") first: folders made on their own, folders
    /// of sites, and the folders above them (`a/b` makes `a` too).
    pub fn folders(&self) -> Vec<String> {
        let mut all: std::collections::BTreeSet<String> = std::collections::BTreeSet::from([String::new()]);
        for path in self.folders.iter().chain(self.profiles.iter().map(|p| &p.folder)) {
            let mut path = normalize_folder(path);
            while !path.is_empty() {
                let parent = parent_folder(&path).to_owned();
                all.insert(path);
                path = parent;
            }
        }
        let mut folders: Vec<String> = all.into_iter().collect();
        folders.sort_by_key(|f| f.to_lowercase());
        folders
    }

    /// Makes folder `path` (inside its parent folder, made too if needed) and saves.
    pub fn create_folder(&mut self, path: &str) -> io::Result<()> {
        self.update(|store| store.create_folder_in_memory(path))
    }

    fn create_folder_in_memory(&mut self, path: &str) -> io::Result<()> {
        let path = normalize_folder(path);
        if path.is_empty() || self.folders().contains(&path) {
            return Ok(());
        }
        self.folders.push(path);
        Ok(())
    }

    /// Renames or moves folder `from` to `to`: its sites and the folders inside it go along.
    /// Into an existing folder, the contents are merged.
    pub fn rename_folder(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.update(|store| store.rename_folder_in_memory(from, to))
    }

    fn rename_folder_in_memory(&mut self, from: &str, to: &str) -> io::Result<()> {
        let (from, to) = (normalize_folder(from), normalize_folder(to));
        if from.is_empty() || to.is_empty() || from == to || in_folder(&to, &from) {
            return Ok(());
        }
        for p in &mut self.profiles {
            if in_folder(&p.folder, &from) {
                p.folder = moved(&p.folder, &from, &to);
            }
        }
        for f in &mut self.folders {
            if in_folder(f, &from) {
                *f = moved(f, &from, &to);
            }
        }
        self.folders.sort();
        self.folders.dedup();
        Ok(())
    }

    /// Removes folder `path`; nothing in it is deleted: its sites and the folders inside it move
    /// up to its parent folder.
    pub fn delete_folder(&mut self, path: &str) -> io::Result<()> {
        self.update(|store| store.delete_folder_in_memory(path))
    }

    fn delete_folder_in_memory(&mut self, path: &str) -> io::Result<()> {
        let path = normalize_folder(path);
        if path.is_empty() {
            return Ok(());
        }
        let parent = parent_folder(&path).to_owned();
        for p in &mut self.profiles {
            if in_folder(&p.folder, &path) {
                // Its own sites go after those of the parent folder.
                if p.folder == path {
                    p.order = None;
                }
                p.folder = moved(&p.folder, &path, &parent);
            }
        }
        self.folders.retain(|f| f != &path);
        for f in &mut self.folders {
            if in_folder(f, &path) {
                *f = moved(f, &path, &parent);
            }
        }
        self.folders.retain(|f| !f.is_empty());
        self.folders.sort();
        self.folders.dedup();
        Ok(())
    }

    /// The sites in folder `path` and the folders inside it.
    pub fn sites_in_folder(&self, path: &str) -> usize {
        let path = normalize_folder(path);
        self.profiles.iter().filter(|p| in_folder(&p.folder, &path)).count()
    }

    /// Moves site `id` into `folder` and saves.
    pub fn move_site(&mut self, id: &str, folder: &str) -> io::Result<()> {
        self.update(|store| store.move_site_in_memory(id, folder))
    }

    fn move_site_in_memory(&mut self, id: &str, folder: &str) -> io::Result<()> {
        let folder = normalize_folder(folder);
        match self.profiles.iter_mut().find(|p| p.id == id) {
            Some(p) if p.folder != folder => {
                p.folder = folder;
                p.order = None;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Puts site `id` into `folder` right before the site `before` (last if `None`, or if that
    /// site is no longer there) and saves. The folder's sites keep this order from then on.
    pub fn place_site(&mut self, id: &str, folder: &str, before: Option<&str>) -> io::Result<()> {
        self.update(|store| store.place_site_in_memory(id, folder, before))
    }

    fn place_site_in_memory(&mut self, id: &str, folder: &str, before: Option<&str>) -> io::Result<()> {
        let folder = normalize_folder(folder);
        let Some(site) = self.profiles.iter().position(|p| p.id == id) else {
            return Ok(());
        };
        let mut sites: Vec<usize> = (0..self.profiles.len()).filter(|&i| i != site && self.profiles[i].folder == folder).collect();
        sites.sort_by_cached_key(|&i| self.profiles[i].list_key());
        let at = before.and_then(|b| sites.iter().position(|&i| self.profiles[i].id == b)).unwrap_or(sites.len());
        sites.insert(at, site);
        self.profiles[site].folder = folder;
        for (order, i) in (0..).zip(sites) {
            self.profiles[i].order = Some(order);
        }
        Ok(())
    }

    /// Publish memory only after the complete transaction succeeds.
    fn update(&mut self, change: impl FnOnce(&mut Self) -> io::Result<()>) -> io::Result<()> {
        let _lock = crate::fsutil::lock_config(&self.path)?;
        let mut latest = Self::load_locked(self.path.clone())?;
        change(&mut latest)?;
        latest.save()?;
        *self = latest;
        Ok(())
    }

    /// Refreshes cached lists without discarding them on a read error.
    pub fn reload(&mut self) -> io::Result<()> {
        *self = Self::load(self.path.clone())?;
        Ok(())
    }

    fn save(&self) -> io::Result<()> {
        let file = ProfileFile { folders: self.folders.clone(), sessions: self.profiles.clone(), templates: self.templates.clone() };
        let text = toml::to_string_pretty(&file).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        write_atomic(&self.path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_charset_survives_profile_serialization() {
        for charset in Charset::ALL {
            let profile = SessionProfile { charset, ..SessionProfile::new().unwrap() };
            let encoded = toml::to_string(&profile).unwrap();
            let decoded: SessionProfile = toml::from_str(&encoded).unwrap();
            assert_eq!(decoded.charset, charset);
        }
    }

    #[test]
    fn recovery_rechecks_repairs_and_preserves_each_malformed_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        std::fs::write(&path, "invalid = [").unwrap();
        assert!(ProfileStore::load(&path).is_err());
        // Another writer repairs the file before recovery acquires the lock.
        std::fs::write(&path, "[[session]]\nid = 'fixed'\nhost = 'example'\n").unwrap();
        let (store, backup) = ProfileStore::recover_invalid(&path).unwrap();
        assert!(backup.is_none());
        assert!(store.get("fixed").is_some());
        let mut backups = Vec::new();
        for text in ["invalid = [", "another = ["] {
            std::fs::write(&path, text).unwrap();
            let (store, backup) = ProfileStore::recover_invalid(&path).unwrap();
            assert!(store.profiles().is_empty());
            let backup = backup.unwrap();
            assert_eq!(std::fs::read_to_string(&backup).unwrap(), text);
            assert!(!path.exists());
            backups.push(backup);
        }
        assert_ne!(backups[0], backups[1]);
        assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), "invalid = [");
    }

    #[test]
    fn stale_stores_preserve_other_sites_templates_and_folder_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        let mut a = ProfileStore::load(&path).unwrap();
        let mut b = ProfileStore::load(&path).unwrap();
        let first = SessionProfile { folder: "lab/sub".into(), ..SessionProfile::new().unwrap() };
        let second = SessionProfile::new().unwrap();
        a.upsert(first.clone()).unwrap();
        b.upsert(second.clone()).unwrap();
        assert_eq!(b.profiles().len(), 2);
        let template = SiteTemplate { sites: vec![first.id.clone(), second.id.clone()], ..SiteTemplate::new().unwrap() };
        a.upsert_template(template.clone()).unwrap();
        b.rename_folder("lab", "prod").unwrap();
        a.remove(&first.id).unwrap();
        b.create_folder("empty").unwrap();
        a.reload().unwrap();
        assert_eq!(a.profiles(), &[second]);
        assert_eq!(a.template(&template.id).unwrap().sites.len(), 1);
        assert!(a.folders().contains(&"empty".into()));
        b.remove_template(&template.id).unwrap();
        a.delete_folder("empty").unwrap();
        assert!(a.templates().is_empty());
        assert!(!a.folders().contains(&"empty".into()));
    }

    #[test]
    fn failed_transactions_preserve_file_and_cached_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        let mut store = ProfileStore::load(&path).unwrap();
        let site = SessionProfile::new().unwrap();
        store.upsert(site.clone()).unwrap();
        let guard = crate::fsutil::lock_config(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(store.remove(&site.id).unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert_eq!(store.profiles(), std::slice::from_ref(&site));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        drop(guard);
        std::fs::write(&path, "invalid = [").unwrap();
        assert!(store.remove(&site.id).is_err());
        assert!(store.reload().is_err());
        assert_eq!(store.profiles(), &[site]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "invalid = [");
    }

    #[test]
    fn legacy_ids_are_persisted_once_for_all_windows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        std::fs::write(&path, "[[session]]\nhost = 'legacy'\n[[template]]\nname = 'old'\n").unwrap();
        let a = ProfileStore::load(&path).unwrap();
        let b = ProfileStore::load(&path).unwrap();
        assert_eq!(a.profiles(), b.profiles());
        assert_eq!(a.templates(), b.templates());
    }

    fn wait_file(path: &Path) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !path.exists() {
            assert!(std::time::Instant::now() < deadline, "timeout: {}", path.display());
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn process_worker() {
        let Some(dir) = std::env::var_os("PLAYTERM_PROFILES_TEST_DIR") else { return };
        let dir = PathBuf::from(dir);
        let name = std::env::var("PLAYTERM_PROFILES_TEST_NAME").unwrap();
        let mut store = ProfileStore::load(dir.join("sessions.toml")).unwrap();
        std::fs::write(dir.join(format!("ready-{name}")), "").unwrap();
        wait_file(&dir.join("start"));
        for i in 0..10 {
            store.upsert(SessionProfile { name: format!("{name}-{i}"), ..SessionProfile::new().unwrap() }).unwrap();
        }
    }

    #[test]
    fn concurrent_processes_keep_all_additions() {
        let dir = tempfile::tempdir().unwrap();
        let mut workers: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|name| {
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "profiles::tests::process_worker"])
                    .env("PLAYTERM_PROFILES_TEST_DIR", dir.path())
                    .env("PLAYTERM_PROFILES_TEST_NAME", name)
                    .spawn()
                    .unwrap()
            })
            .collect();
        for name in ["a", "b"] {
            wait_file(&dir.path().join(format!("ready-{name}")));
        }
        std::fs::write(dir.path().join("start"), "").unwrap();
        for worker in &mut workers {
            assert!(worker.wait().unwrap().success());
        }
        assert_eq!(ProfileStore::load(dir.path().join("sessions.toml")).unwrap().profiles().len(), 20);
    }

    #[test]
    fn tab_label_is_saved_and_optional() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        std::fs::write(&path, "[[session]]\nid = \"a\"\nname = \"old\"\nhost = \"h\"\n").unwrap();
        let mut store = ProfileStore::load(&path).unwrap();
        assert_eq!(store.get("a").unwrap().tab_label, "", "older files have no label");
        let mut p = store.get("a").unwrap().clone();
        p.tab_label = "운영".into();
        store.upsert(p).unwrap();
        assert_eq!(ProfileStore::load(&path).unwrap().get("a").unwrap().tab_label, "운영");
    }
    use super::*;

    #[test]
    fn folders_nest_and_survive_renames_and_deletes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        let mut store = ProfileStore::load(&path).unwrap();
        let site = |name: &str, folder: &str| SessionProfile { name: name.into(), folder: folder.into(), ..SessionProfile::new().unwrap() };
        store.upsert(site("web1", " 운영 / 웹 ")).unwrap();
        store.upsert(site("db1", "운영/DB")).unwrap();
        store.upsert(site("lab", "")).unwrap();
        store.create_folder("개발/빈 폴더").unwrap();
        assert_eq!(store.folders(), ["", "개발", "개발/빈 폴더", "운영", "운영/DB", "운영/웹"]);
        assert_eq!(store.sites_in_folder("운영"), 2);

        // Empty folders are kept in the file.
        let reloaded = ProfileStore::load(&path).unwrap();
        assert_eq!(reloaded.folders(), store.folders());

        // A rename moves what is inside.
        store.rename_folder("운영", "prod").unwrap();
        let folder_of = |s: &ProfileStore, name: &str| s.profiles().iter().find(|p| p.name == name).unwrap().folder.clone();
        assert_eq!(folder_of(&store, "web1"), "prod/웹");
        assert_eq!(folder_of(&store, "db1"), "prod/DB");
        assert!(!store.folders().contains(&"운영".to_owned()));
        // Not into itself.
        store.rename_folder("prod", "prod/x").unwrap();
        assert_eq!(folder_of(&store, "web1"), "prod/웹");

        // A delete moves the contents up; no site is lost.
        store.delete_folder("prod").unwrap();
        assert_eq!(folder_of(&store, "web1"), "웹");
        assert_eq!(folder_of(&store, "db1"), "DB");
        store.delete_folder("개발").unwrap();
        assert_eq!(store.folders(), ["", "DB", "빈 폴더", "웹"]);
        assert_eq!(store.profiles().len(), 3);

        let id = store.profiles().iter().find(|p| p.name == "lab").unwrap().id.clone();
        store.move_site(&id, "빈 폴더").unwrap();
        assert_eq!(folder_of(&store, "lab"), "빈 폴더");
        assert_eq!(ProfileStore::load(&path).unwrap().folders(), store.folders());
    }

    #[test]
    fn sites_keep_the_order_they_are_put_in() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        let mut store = ProfileStore::load(&path).unwrap();
        for (name, folder) in [("c", "x"), ("a", "x"), ("b", "x"), ("z", "")] {
            store.upsert(SessionProfile { name: name.into(), folder: folder.into(), ..SessionProfile::new().unwrap() }).unwrap();
        }
        let id = |s: &ProfileStore, name: &str| s.profiles().iter().find(|p| p.name == name).unwrap().id.clone();
        let names = |s: &ProfileStore, folder: &str| {
            let mut sites: Vec<_> = s.profiles().iter().filter(|p| p.folder == folder).collect();
            sites.sort_by_key(|p| p.list_key());
            sites.iter().map(|p| p.name.as_str()).collect::<String>()
        };
        assert_eq!(names(&store, "x"), "abc", "by name until arranged");
        let (a, b, c, z) = (id(&store, "a"), id(&store, "b"), id(&store, "c"), id(&store, "z"));
        let old_copy = store.get(&b).unwrap().clone();
        store.place_site(&c, "x", Some(&a)).unwrap();
        assert_eq!(names(&store, "x"), "cab");
        store.place_site(&c, "x", None).unwrap();
        assert_eq!(names(&store, "x"), "abc");
        store.place_site(&z, "x", Some(&b)).unwrap();
        assert_eq!(names(&ProfileStore::load(&path).unwrap(), "x"), "azbc", "from another folder, and saved");

        // Saving an editor's older copy keeps the place; new and duplicated sites go last.
        store.upsert(old_copy).unwrap();
        assert_eq!(names(&store, "x"), "azbc");
        store.upsert(SessionProfile { name: "0".into(), ..store.get(&a).unwrap().duplicate().unwrap() }).unwrap();
        assert_eq!(names(&store, "x"), "azbc0");

        // In another folder the old place means nothing.
        store.move_site(&a, "").unwrap();
        assert_eq!(store.get(&a).unwrap().order, None);
        store.delete_folder("x").unwrap();
        assert_eq!(names(&store, ""), "0abcz");
    }

    #[test]
    fn folder_paths() {
        assert_eq!(normalize_folder(" a / b//c "), "a/b/c");
        assert_eq!(parent_folder("a/b/c"), "a/b");
        assert_eq!(parent_folder("a"), "");
        assert_eq!(folder_name("a/b/c"), "c");
        assert!(in_folder("a/b", "a") && in_folder("a", "a") && !in_folder("ab", "a"));
        assert_eq!(moved("a/b/c", "a/b", "x"), "x/c");
        assert_eq!(moved("a/b", "a/b", ""), "");
    }

    #[test]
    fn templates_are_saved_and_follow_site_removal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        let mut store = ProfileStore::load(&path).unwrap();
        let a = SessionProfile { host: "a".into(), ..SessionProfile::new().unwrap() };
        let b = SessionProfile { host: "b".into(), ..SessionProfile::new().unwrap() };
        store.upsert(a.clone()).unwrap();
        store.upsert(b.clone()).unwrap();
        let template = SiteTemplate {
            name: "lab".into(),
            sites: vec![b.id.clone(), a.id.clone()],
            layout: TemplateLayout::Grid,
            ..SiteTemplate::new().unwrap()
        };
        store.upsert_template(template.clone()).unwrap();
        assert_eq!(ProfileStore::load(&path).unwrap().template(&template.id), Some(&template));

        store.remove(&b.id).unwrap();
        let reloaded = ProfileStore::load(&path).unwrap();
        assert_eq!(reloaded.template(&template.id).unwrap().sites, vec![a.id.clone()], "a deleted site leaves its templates");
        store.remove_template(&template.id).unwrap();
        assert!(ProfileStore::load(&path).unwrap().templates().is_empty());
        assert!(!std::fs::read_to_string(&path).unwrap().contains("[[template]]"), "no empty section");
    }

    #[test]
    fn legacy_connection_settings_keep_their_serialized_shape() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        std::fs::write(&path, include_str!("../tests/fixtures/sessions-v0.6.0.toml")).unwrap();
        let mut store = ProfileStore::load(&path).unwrap();
        let profile = store.get("v060").unwrap().clone();
        assert_eq!(profile.protocol, Protocol::Ssh);
        assert_eq!(profile.forwards[0].kind, playterm_types::ForwardKind::Remote);
        assert_eq!(profile.forwards[0].bind_host, "127.0.0.2");
        assert_eq!(profile.keepalive.mode, playterm_types::KeepAliveMode::Text);
        assert_eq!(profile.keepalive.text, "\\r");
        assert_eq!(profile.serial.parity, playterm_types::SerialParity::Even);
        assert_eq!(profile.serial.line_summary(), "115200 7E2");
        assert_eq!(profile.rdp.gateway(), Some("gateway.example:8443"));
        assert!(profile.rdp.drive_read_only && profile.rdp.printer);
        store.upsert(profile.clone()).unwrap();
        let reloaded = ProfileStore::load(&path).unwrap();
        assert_eq!(reloaded.get("v060"), Some(&profile));
        // Every explicitly stored legacy value keeps the same table/key names and representation.
        let before: toml::Value = toml::from_str(include_str!("../tests/fixtures/sessions-v0.6.0.toml")).unwrap();
        let after: toml::Value = toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for section in ["forward", "keepalive", "serial", "rdp"] {
            assert_eq!(before["session"][0][section], after["session"][0][section], "{section}");
        }
    }

    #[test]
    fn paste_delay_is_stored_only_when_set() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        let mut store = ProfileStore::load(&path).unwrap();
        let mut p = SessionProfile { name: "switch".into(), host: "10.0.0.2".into(), ..SessionProfile::new().unwrap() };
        store.upsert(p.clone()).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("paste_delay"), "older versions see no new table");
        p.paste_delay = PasteDelay { line_ms: 300, char_ms: 2 };
        store.upsert(p.clone()).unwrap();
        assert_eq!(ProfileStore::load(&path).unwrap().get(&p.id).unwrap().paste_delay, p.paste_delay);
    }

    #[test]
    fn serial_older_settings_keep_the_old_behaviour_and_defaults_are_not_written() {
        let old: playterm_types::SerialSettings = toml::from_str("port = 'COM3'\nbaud = 115200").unwrap();
        assert!(old.dtr && old.rts && !old.local_echo);
        assert_eq!(old.break_duration(), std::time::Duration::from_millis(300));
        let text = toml::to_string(&old).unwrap();
        for key in ["dtr", "rts", "break_ms", "local_echo"] {
            assert!(!text.contains(key), "{key} in {text}");
        }
        let set = playterm_types::SerialSettings { dtr: false, break_ms: 1500, local_echo: true, ..old };
        assert_eq!(toml::from_str::<playterm_types::SerialSettings>(&toml::to_string(&set).unwrap()).unwrap(), set);
    }

    #[test]
    fn serial_break_length_and_rts_ownership() {
        let s = playterm_types::SerialSettings { break_ms: 1, ..Default::default() };
        assert_eq!(s.break_duration().as_millis(), playterm_types::SerialSettings::MIN_BREAK_MS.into());
        assert!(!playterm_types::SerialSettings { flow: playterm_types::SerialFlow::Hardware, ..Default::default() }.controls_rts());
    }

    #[test]
    fn roundtrip_and_remove() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("sessions.toml");

        let mut store = ProfileStore::load(&path).unwrap();
        assert!(store.profiles().is_empty());

        let a = SessionProfile {
            name: "router".into(),
            folder: "lab".into(),
            protocol: Protocol::Telnet,
            host: "10.0.0.1".into(),
            port: 23,
            charset: Charset::Cp949,
            ..SessionProfile::new().unwrap()
        };
        let b = SessionProfile {
            host: "web01".into(),
            username: "deploy".into(),
            forwards: vec![ForwardRule::parse(playterm_types::ForwardKind::Local, "8080:db:5432").unwrap()],
            ..SessionProfile::new().unwrap()
        };
        store.upsert(a.clone()).unwrap();
        store.upsert(b.clone()).unwrap();

        let mut a = a;
        a.auto_login = AutoLogin { enabled: true, steps: AutoLogin::standard_steps() };
        a.keepalive = KeepAlive { mode: playterm_types::KeepAliveMode::Text, interval: 300, text: "\\r".into() };
        a.tab_color = Some(TabColor::Red);
        store.upsert(a.clone()).unwrap();
        assert_eq!(ProfileStore::load(&path).unwrap().get(&a.id), Some(&a), "login steps are saved");

        let serial = SessionProfile {
            protocol: Protocol::Serial,
            serial: SerialSettings { port: "COM3".into(), baud: 115200, ..Default::default() },
            log: LogSettings { auto: true, timestamps: true, ..Default::default() },
            ..SessionProfile::new().unwrap()
        };
        assert_eq!(serial.display_name(), "COM3");
        store.upsert(serial.clone()).unwrap();
        let reloaded = ProfileStore::load(&path).unwrap();
        assert_eq!(reloaded.get(&serial.id), Some(&serial));
        store.remove(&serial.id).unwrap();

        let reloaded = ProfileStore::load(&path).unwrap();
        assert_eq!(reloaded.profiles(), &[a.clone(), b.clone()]);
        assert_eq!(reloaded.folders(), vec!["".to_owned(), "lab".to_owned()]);
        assert_eq!(b.display_name(), "deploy@web01");

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("protocol = \"telnet\""), "{text}");
        assert!(text.contains("charset = \"cp949\""), "{text}");
        assert!(text.contains("tab_color = \"red\""), "{text}");

        store.upsert(SessionProfile { name: "core".into(), ..a.clone() }).unwrap();
        store.remove(&b.id).unwrap();
        let reloaded = ProfileStore::load(&path).unwrap();
        assert_eq!(reloaded.profiles().len(), 1);
        assert_eq!(reloaded.profiles()[0].name, "core");
    }

    #[test]
    fn unidentified_drafts_never_mutate_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        let mut store = ProfileStore::empty(&path);
        let site = SessionProfile::new().unwrap();
        store.upsert(site.clone()).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(store.upsert(SessionProfile::default()).is_err());
        assert!(store.upsert_template(SiteTemplate::default()).is_err());
        assert_eq!(store.profiles(), &[site]);
        assert!(store.templates().is_empty());
        assert_eq!(std::fs::read(path).unwrap(), before);
    }

    #[test]
    fn entropy_errors_reach_creation_duplication_loading_and_atomic_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        let original = "[[session]]\nhost = 'legacy.example'\n";
        std::fs::write(&path, original).unwrap();
        let site = SessionProfile::new().unwrap();
        crate::fsutil::with_id_entropy_failure(|| {
            assert!(SessionProfile::new().is_err());
            assert!(SiteTemplate::new().is_err());
            assert!(SessionProfile::default().ensure_id().is_err());
            assert!(SiteTemplate::default().ensure_id().is_err());
            assert!(site.duplicate().is_err());
            assert!(ProfileStore::load(&path).is_err());
            assert!(crate::fsutil::write_atomic(&path, b"replacement").is_err());
        });
        assert_eq!(std::fs::read_to_string(path).unwrap(), original);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        std::fs::write(&path, "[[session]]\nid = \"x\"\nhost = \"h\"\n").unwrap();
        let store = ProfileStore::load(&path).unwrap();
        let p = &store.profiles()[0];
        assert_eq!((p.id.as_str(), p.port, p.protocol), ("x", 22, Protocol::Ssh));
        assert!(p.use_agent && p.identity_file.is_empty(), "files from older versions keep agent auth on");
        assert!(!p.agent_forwarding && p.certificate_file.is_empty(), "older sites never enable agent forwarding");
        assert_eq!(p.keepalive, KeepAlive::default(), "and get protocol keep-alives");
    }

    #[test]
    fn toml_round_trip() {
        let p = SessionProfile {
            name: "core".into(),
            host: "10.0.0.1".into(),
            username: "admin".into(),
            certificate_file: "~/.ssh/work-cert.pub".into(),
            agent_forwarding: true,
            tab_color: Some(TabColor::Blue),
            auto_login: AutoLogin { enabled: true, steps: AutoLogin::standard_steps() },
            ..SessionProfile::new().unwrap()
        };
        assert_eq!(SessionProfile::from_toml(&p.to_toml().unwrap()).unwrap(), p);
        assert!(SessionProfile::from_toml("host = 5").is_err());
    }

    #[test]
    fn duplicate_gets_new_id() {
        let p = SessionProfile { host: "h".into(), ..SessionProfile::new().unwrap() };
        let d = p.duplicate().unwrap();
        assert_ne!(p.id, d.id);
        assert_eq!(p.host, d.host);
    }
}
