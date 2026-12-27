//! Saved sites and the password vault: saving, duplicating and deleting sites, the vault's
//! passwords, and exporting and importing the site list.

use playterm_config::{ExportedSite, SITES_EXTENSION, VaultError, VaultKind};

use super::*;

impl PlaytermApp {
    pub(super) fn report<E: std::fmt::Display>(&mut self, what: &str, result: Result<(), E>) {
        if let Err(e) = result {
            self.status = Some(format!("{what}: {e}"));
        }
    }

    pub(super) fn save_profile(&mut self, profile: SessionProfile, password: Option<Zeroizing<String>>, connect: bool) -> bool {
        let id = profile.id.clone();
        let save_password = profile.save_password;
        if let Err(e) = self.store.upsert(profile) {
            self.report(t!("common.could_not_save_the_site"), Err(e));
            return false;
        }

        if !save_password {
            self.forget_secret(&id);
        } else if password.is_none() {
            // The user edited the site here: its saved password follows the new target.
            if self.open_vault(false) == Gate::Open {
                let target = self.store.get(&id).map(vault_target).unwrap_or_default();
                let r = self.vault.rebind(&id, &target);
                self.report(t!("common.could_not_update_the_saved_passwords"), r);
            } else {
                self.vault_todo.push(VaultTodo::Rebind(id.clone()));
            }
        }
        match password {
            Some(password) if save_password => self.store_secret(id, password, connect),
            Some(password) if connect => {
                // Not saved: use it for this connection only.
                if let Some(p) = self.store.get(&id).cloned() {
                    self.open_session(&p, Some(password.into()), Some(p.display_name()));
                }
            }
            _ if connect => self.connect_saved(&id),
            _ => {}
        }
        true
    }

    /// Saves the password typed at a successful login for site `id`, unlocking (or creating)
    /// the vault first if needed. The site is marked as saving its password only once it is
    /// stored, so a cancelled vault dialog changes nothing.
    pub(super) fn save_site_password(&mut self, id: String, password: Zeroizing<String>) {
        if self.store.get(&id).is_none() {
            return;
        }
        let reason = t!("app.vault.unlock_the_saved_passwords_to_save_the_password");
        self.with_vault(true, reason, Pending::SaveLogin { id, password });
    }

    /// Stores a login password in the (unlocked) vault and marks the site as saving it.
    pub(super) fn finish_save_login(&mut self, id: &str, password: &str) {
        if let Err(e) = self.set_secret(id, password) {
            self.status = Some(format!("{}: {e}", t!("app.vault.could_not_save_the_password")));
            return;
        }
        let Some(mut profile) = self.store.get(id).cloned() else { return };
        if !profile.save_password {
            profile.save_password = true;
            let r = self.store.upsert(profile.clone());
            self.report(t!("common.could_not_save_the_site"), r);
        }
        self.info = Some(tr!("app.vault.saved_the_password_of", arg0 = profile.display_name()));
    }

    pub(super) fn store_secret(&mut self, id: String, password: Zeroizing<String>, connect: bool) {
        let target = self.connect_target.take();
        let reason = t!("app.vault.unlock_the_saved_passwords_to_save_the_password");
        self.with_vault(true, reason, Pending::StoreSecret { id, password, connect, target });
    }

    /// Opens the saved passwords if they are not open yet, with the key in the keychain;
    /// `create` makes the vault if there is none. Those of an older version need their master
    /// password (once): [`Gate::Master`].
    pub(super) fn open_vault(&mut self, create: bool) -> Gate {
        if self.vault.is_unlocked() {
            return Gate::Open;
        }
        let opened = match self.vault.kind() {
            Ok(VaultKind::Master) => return Gate::Master,
            Ok(VaultKind::Missing) if !create => return Gate::Closed,
            Ok(VaultKind::Missing) => match self.vault.create() {
                // Made in another window just now.
                Err(VaultError::AlreadyExists) => self.vault.open(),
                r => r,
            },
            Ok(VaultKind::Local) => self.vault.open(),
            Err(e) => Err(e),
        };
        match opened {
            Ok(()) => {
                self.vault_opened();
                Gate::Open
            }
            Err(e) => {
                self.status = Some(format!("{}: {e}", t!("app.vault.could_not_open_the_saved_passwords")));
                Gate::Closed
            }
        }
    }

    /// Carries out `pending` with the saved passwords: at once if they open without asking,
    /// after the master password of an older vault (asked with `reason`), or without them.
    pub(super) fn with_vault(&mut self, create: bool, reason: impl Into<String>, pending: Pending) {
        match self.open_vault(create) {
            Gate::Open => self.vault_ready(pending),
            Gate::Master => self.modal = Some(Modal::Vault(VaultDialog::new(VaultMode::Unlock, reason), pending)),
            Gate::Closed => self.vault_cancelled(pending),
        }
    }

    /// Applies what waited for the saved passwords to open.
    fn vault_opened(&mut self) {
        // Said once: without a keychain the key is only as safe as the settings folder.
        if self.vault.key_in_file() && !std::mem::replace(&mut self.key_file_noted, true) {
            self.status = Some(t!("app.vault.there_is_no_keychain_on_this_computer_so").into());
        }
        // Changes made while it was locked. Nothing else is removed: the site list may be
        // incomplete (unreadable file, another window), and a lost password cannot come back.
        for todo in std::mem::take(&mut self.vault_todo) {
            let r = match todo {
                VaultTodo::Forget(id) => self.vault.remove(&id),
                VaultTodo::Rebind(id) => match self.store.get(&id).map(vault_target) {
                    Some(target) => self.vault.rebind(&id, &target),
                    None => Ok(()),
                },
            };
            self.report(t!("common.could_not_update_the_saved_passwords"), r);
        }
        // Passwords saved by older versions get the target of their site as it is now.
        let store = &self.store;
        let r = self.vault.bind_missing(|id| store.get(id).filter(|p| p.save_password && may_bind_unbound(p)).map(vault_target));
        self.report(t!("common.could_not_update_the_saved_passwords"), r);
    }

    /// Runs once the vault is open (after asking for the master password of an older one).
    pub(super) fn vault_ready(&mut self, pending: Pending) {
        if !self.vault.is_unlocked() {
            return self.vault_cancelled(pending);
        }
        self.vault_opened();
        match pending {
            Pending::Unlock => {}
            Pending::Export => self.choose_export_file(),
            Pending::StoreSecrets(secrets) => {
                for (id, password) in secrets {
                    let r = self.set_secret(&id, &password);
                    self.report(t!("app.vault.could_not_save_the_password"), r);
                }
            }
            Pending::Connect(id, target) => self.connect_in(target, |app| app.connect_saved(&id)),
            Pending::ConnectMany(ids, layout) => self.open_many(&ids, layout, true),
            Pending::Reconnect(id) => {
                if let Some(i) = self.index_of(id) {
                    self.restore_and_reconnect(i);
                }
            }
            Pending::StoreSecret { id, password, connect, target } => {
                let r = self.set_secret(&id, &password);
                self.report(t!("app.vault.could_not_save_the_password"), r);
                if connect {
                    self.connect_in(target, |app| app.connect_saved(&id));
                }
            }
            Pending::SaveLogin { id, password } => self.finish_save_login(&id, &password),
        }
    }

    /// The vault dialog was dismissed: carry on without stored secrets.
    pub(super) fn vault_cancelled(&mut self, pending: Pending) {
        match pending {
            Pending::Unlock => {}
            // The sites go without the passwords.
            Pending::Export => self.choose_export_file(),
            // The imported sites ask for their passwords.
            Pending::StoreSecrets(secrets) => {
                for (id, _) in secrets {
                    if let Some(mut p) = self.store.get(&id).cloned() {
                        p.save_password = false;
                        let r = self.store.upsert(p);
                        self.report(t!("common.could_not_save_the_site"), r);
                    }
                }
                self.status = Some(t!("app.vault.the_passwords_of_the_imported_sites_were_not").into());
            }
            Pending::Connect(id, target) => {
                if let Some(p) = self.store.get(&id).cloned() {
                    self.connect_in(target, |app| app.open_session(&p, None, Some(p.display_name())));
                }
            }
            // Each site asks for its password.
            Pending::ConnectMany(ids, layout) => self.open_many(&ids, layout, false),
            Pending::Reconnect(id) => {
                if let Some(i) = self.index_of(id) {
                    let waker = self.waker.clone();
                    self.sessions[i].reconnect(&self.net, waker);
                }
            }
            Pending::SaveLogin { .. } => {
                self.status = Some(t!("app.vault.the_password_was_not_saved").into());
            }
            Pending::StoreSecret { id, password, connect, target } => {
                self.status = Some(t!("app.vault.the_password_was_not_saved").into());
                if connect && let Some(p) = self.store.get(&id).cloned() {
                    let password = Password::from(password);
                    self.connect_in(target, |app| app.open_session(&p, Some(password), Some(p.display_name())));
                }
            }
        }
    }

    /// Saves a copy of a site (with its stored password, if the vault is open). Returns the copy.
    pub(super) fn duplicate_profile(&mut self, id: &str) -> Option<SessionProfile> {
        let original = self.store.get(id)?.clone();
        if original.save_password {
            self.open_vault(false);
        }
        let mut copy = match original.duplicate() {
            Ok(copy) => copy,
            Err(e) => {
                self.status = Some(format!("{}: {e}", t!("app.vault.could_not_duplicate_the_site")));
                return None;
            }
        };
        // Only a password saved for where the site points now goes with the copy: the copy is
        // bound to its own target, so a changed target would otherwise launder the password.
        let secret = match bound_secret(&self.vault, &original) {
            Ok(secret) => secret,
            Err(saved) => {
                let now = vault_target(&original);
                let saved = if saved.is_empty() { t!("app.vault.unknown").to_owned() } else { saved };
                self.status = Some(tr!(
                    "app.vault.the_target_of_differs_from_when_its_password",
                    arg0 = original.display_name(),
                    now = now,
                    saved = saved
                ));
                None
            }
        };
        copy.save_password &= secret.is_some();
        if let Err(e) = self.store.upsert(copy.clone()) {
            self.report(t!("common.could_not_save_the_site"), Err(e));
            return None;
        }
        if let Some(secret) = secret {
            let r = self.vault.set(&copy.id, &vault_target(&copy), &secret);
            self.report(t!("app.vault.could_not_copy_the_password"), r);
        }
        Some(copy)
    }

    /// Opens the site manager, with `select` selected or a new site started. `target` is the
    /// prompt tab it was opened from, if any.
    pub(super) fn open_site_manager(&mut self, select: Option<&str>, new_site: bool, target: Option<u64>) {
        // Already open (it is not modal): it goes there itself, keeping unsaved edits in view.
        if let Some(manager) = &mut self.site_manager {
            manager.request(select, new_site);
            if target.is_some() {
                self.dialog_target = target;
            }
            return;
        }
        let result = self.store.reload();
        self.report(t!("app.vault.could_not_reload_the_sites"), result);
        let mut manager = SiteManager::default();
        manager.view = self.settings.site_view;
        if new_site {
            manager.new_site();
        } else if let Some(p) = select.and_then(|id| self.store.get(id)) {
            manager.select(p, has_secret(&self.vault, p));
        }
        self.site_manager = Some(manager);
        self.site_manager_opened = true;
        self.dialog_target = target;
    }

    /// Opens the quick-connect dialog; `target` is the prompt tab it was opened from, if any.
    pub(super) fn open_quick_connect(&mut self, target: Option<u64>) {
        self.modal = Some(Modal::QuickConnect(Box::new(QuickConnect::new())));
        self.dialog_target = target;
    }

    pub(super) fn sidebar_action(&mut self, action: SidebarAction) {
        match action {
            SidebarAction::Connect(id) => self.connect_saved(&id),
            SidebarAction::ConnectMany(ids, layout) => self.connect_many(ids, layout),
            SidebarAction::NewTemplate(ids) => self.modal = Some(Modal::Template(Box::new(TemplateDialog::new(ids)))),
            SidebarAction::OpenTemplate(id) => self.open_template(&id),
            SidebarAction::EditTemplate(id) => {
                if let Some(template) = self.store.template(&id).cloned() {
                    self.modal = Some(Modal::Template(Box::new(TemplateDialog::edit(template))));
                }
            }
            SidebarAction::DeleteTemplate(id) => self.modal = Some(Modal::ConfirmDeleteTemplate(id)),
            SidebarAction::Manage(id) => self.open_site_manager(id.as_deref(), false, None),
            SidebarAction::New => self.open_site_manager(None, true, None),
            SidebarAction::Hide => self.show_sidebar = false,
            SidebarAction::ImportPutty => {
                self.modal = Some(Modal::Import(Box::new(ImportDialog::new(&self.store, ImportSource::Putty))));
            }
            SidebarAction::ImportXshell => {
                self.modal = Some(Modal::Import(Box::new(ImportDialog::new(&self.store, ImportSource::Xshell))));
            }
            SidebarAction::ImportSecureCrt => {
                self.modal = Some(Modal::Import(Box::new(ImportDialog::new(&self.store, ImportSource::SecureCrt))));
            }
            SidebarAction::ImportSites => self.import_sites(),
            SidebarAction::Duplicate(id) => {
                self.duplicate_profile(&id);
            }
            SidebarAction::Delete(id) => self.modal = Some(Modal::ConfirmDelete(id)),
            SidebarAction::UnlockVault => self.unlock_vault(),
        }
    }

    /// Opens the saved passwords of an older version with their master password (the sidebar's
    /// "Unlock"); from then on they open without it.
    pub(super) fn unlock_vault(&mut self) {
        self.with_vault(false, "", Pending::Unlock);
    }

    /// Exports the site list with the saved passwords, encrypted with a master password asked
    /// for now. Passwords of an older version are opened first (or left out).
    pub(super) fn export_sites(&mut self) {
        if let Err(e) = self.store.reload() {
            self.report(t!("app.vault.could_not_reload_the_sites"), Err(e));
        }
        if self.store.profiles().is_empty() {
            self.status = Some(t!("app.vault.there_are_no_sites_to_export").into());
            return;
        }
        if self.store.profiles().iter().any(|p| p.save_password) {
            let reason = t!("app.vault.unlock_the_saved_passwords_to_export_them");
            self.with_vault(false, reason, Pending::Export);
        } else {
            self.choose_export_file();
        }
    }

    /// Asks where to export the site list, then for the master password to encrypt it with.
    fn choose_export_file(&mut self) {
        let Some(path) = crate::picker::Picker::new(crate::picker::Kind::Save, t!("app.vault.export_sites"))
            .file_name(format!("playterm-sites.{SITES_EXTENSION}"))
            .filter(t!("app.vault.exported_playterm_sites"), &[SITES_EXTENSION])
            .pick_one()
        else {
            return;
        };
        self.modal = Some(Modal::Sites(VaultDialog::new(VaultMode::Export, ""), SitesJob::Export(path)));
    }

    /// Asks for a site list exported by playterm, then for its master password.
    pub(super) fn import_sites(&mut self) {
        let Some(path) = crate::picker::Picker::new(crate::picker::Kind::File, t!("app.vault.import_sites"))
            .filter(t!("app.vault.exported_playterm_sites"), &[SITES_EXTENSION])
            .pick_one()
        else {
            return;
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let reason = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.modal = Some(Modal::Sites(VaultDialog::new(VaultMode::Import, reason), SitesJob::Import(text)));
            }
            Err(e) => self.status = Some(format!("{}: {e}", t!("app.vault.could_not_read_the_file"))),
        }
    }

    /// The sites to export, each with its saved password if it has one for where it points now.
    fn sites_to_export(&self) -> Vec<ExportedSite> {
        self.store
            .profiles()
            .iter()
            .map(|p| {
                let password = if p.save_password { bound_secret(&self.vault, p).ok().flatten() } else { None };
                ExportedSite { profile: p.clone(), password }
            })
            .collect()
    }

    /// The master password of an export or import was typed: does it off the UI thread.
    pub(super) fn start_sites_job(&mut self, ctx: &egui::Context, mut dialog: VaultDialog, job: SitesJob, password: Zeroizing<String>) {
        let task = match &job {
            SitesJob::Export(path) => {
                let sites = self.sites_to_export();
                let path = path.clone();
                self.vault_worker.run(
                    move || {
                        let text = playterm_config::export_sites(&password, &sites)?;
                        std::fs::write(&path, text)?;
                        let passwords = sites.iter().filter(|s| s.password.is_some()).count();
                        Ok(SitesDone::Exported { path, sites: sites.len(), passwords })
                    },
                    ctx.clone(),
                )
            }
            SitesJob::Import(text) => {
                let text = text.clone();
                self.vault_worker.run(move || playterm_config::import_sites(&password, &text).map(SitesDone::Imported), ctx.clone())
            }
        };
        match task {
            Ok(task) => {
                dialog.clear_secrets();
                self.modal = Some(Modal::SitesWorking(dialog, job, task));
            }
            Err(e) => {
                dialog.fail(e.to_string());
                self.modal = Some(Modal::Sites(dialog, job));
            }
        }
    }

    /// An export or import finished.
    pub(super) fn sites_done(&mut self, done: SitesDone) {
        match done {
            SitesDone::Exported { path, sites, passwords } => {
                let left_out = self.store.profiles().iter().filter(|p| p.save_password).count().saturating_sub(passwords);
                let mut text =
                    tr!("app.vault.exported_sites_with_passwords_to", count = sites, passwords = passwords, path = path.display());
                if left_out > 0 {
                    text = format!("{text} {}", tr!("app.vault.saved_passwords_were_left_out", count = left_out));
                }
                self.info = Some(text);
            }
            SitesDone::Imported(sites) => match ImportDialog::exported(&self.store, sites) {
                Ok(dialog) => self.modal = Some(Modal::Import(Box::new(dialog))),
                Err(e) => self.status = Some(format!("{}: {e}", t!("app.vault.import_sites"))),
            },
        }
    }

    /// Stores the passwords that came with imported sites.
    pub(super) fn store_imported_secrets(&mut self, secrets: Vec<(String, Zeroizing<String>)>) {
        if !secrets.is_empty() {
            let reason = t!("app.vault.unlock_the_saved_passwords_to_add_the_imported");
            self.with_vault(true, reason, Pending::StoreSecrets(secrets));
        }
    }

    /// Shows the site manager, if open, and applies its outcome.
    pub(super) fn show_site_manager(&mut self, ctx: &egui::Context) {
        let Some(mut manager) = self.site_manager.take() else { return };
        if std::mem::take(&mut self.site_manager_opened) {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        let vault = &self.vault;
        let keys_free = !self.dock.has_focus() && self.modal.is_none();
        manager.macros = self.settings.macros.iter().map(|m| m.name.clone()).collect();
        let result = manager.show(ctx, &self.store, &|p| has_secret(vault, p), keys_free);
        let target = self.dialog_target;
        match result {
            SiteManagerResult::Open => self.site_manager = Some(manager),
            SiteManagerResult::Close => {}
            SiteManagerResult::Save { profile, password, connect, close } => {
                let saved_profile = profile.clone();
                let mut saved = false;
                self.connect_in(target, |app| saved = app.save_profile(*profile, password, connect));
                if saved {
                    manager.select(&saved_profile, has_secret(&self.vault, &saved_profile));
                } else {
                    manager.save_failed();
                }
                if !saved || (!connect && !close) {
                    self.site_manager = Some(manager);
                }
            }
            SiteManagerResult::Connect(id) => self.connect_in(target, |app| app.connect_saved(&id)),
            SiteManagerResult::Duplicate(id) => {
                if let Some(copy) = self.duplicate_profile(&id) {
                    manager.select(&copy, has_secret(&self.vault, &copy));
                }
                self.site_manager = Some(manager);
            }
            SiteManagerResult::Delete(id) => {
                self.site_manager = Some(manager);
                self.modal = Some(Modal::ConfirmDelete(id));
            }
            SiteManagerResult::CreateFolder(path) => {
                let r = self.store.create_folder(&path);
                self.report(t!("app.vault.could_not_create_the_folder"), r);
                self.site_manager = Some(manager);
            }
            SiteManagerResult::RenameFolder { from, to } => {
                let r = self.store.rename_folder(&from, &to);
                self.report(t!("app.vault.could_not_rename_the_folder"), r);
                manager.refresh(&self.store, &|p| has_secret(&self.vault, p));
                self.site_manager = Some(manager);
            }
            SiteManagerResult::DeleteFolder(path) => {
                let r = self.store.delete_folder(&path);
                self.report(t!("app.vault.could_not_delete_the_folder"), r);
                manager.refresh(&self.store, &|p| has_secret(&self.vault, p));
                self.site_manager = Some(manager);
            }
            SiteManagerResult::PlaceSite { id, folder, before } => {
                let r = self.store.place_site(&id, &folder, before.as_deref());
                self.report(t!("app.vault.could_not_move_the_site"), r);
                manager.refresh(&self.store, &|p| has_secret(&self.vault, p));
                self.site_manager = Some(manager);
            }
            SiteManagerResult::MoveSite { id, folder } => {
                let r = self.store.move_site(&id, &folder);
                self.report(t!("app.vault.could_not_move_the_site"), r);
                manager.refresh(&self.store, &|p| has_secret(&self.vault, p));
                self.site_manager = Some(manager);
            }
        }
        // Tree or grid, remembered for the next time.
        if let Some(manager) = &self.site_manager
            && manager.view != self.settings.site_view
        {
            self.settings.site_view = manager.view;
            self.settings_unsaved = Some(Instant::now());
        }
        if self.site_manager.is_none() {
            self.dialog_target = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_goes_only_where_it_was_saved_for() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = playterm_config::Vault::new(dir.path().join("vault.bin"));
        vault.create().unwrap();
        let site =
            SessionProfile { id: "a".into(), host: "db01".into(), port: 22, username: "ops".into(), ..SessionProfile::new().unwrap() };
        assert!(matches!(bound_secret(&vault, &site), Ok(None)), "no password saved");
        vault.set("a", &vault_target(&site), "s3cret").unwrap();
        assert_eq!(bound_secret(&vault, &site).unwrap().as_deref().map(String::as_str), Some("s3cret"));
        // The file was changed to point elsewhere: the password is not handed out.
        let moved = SessionProfile { host: "evil.example".into(), ..site.clone() };
        assert_eq!(bound_secret(&vault, &moved).unwrap_err(), vault_target(&site));
        let other_user = SessionProfile { username: "root".into(), ..site.clone() };
        assert!(bound_secret(&vault, &other_user).is_err());
    }

    fn rdp_site(gateway: &str, gateway_user: &str) -> SessionProfile {
        let rdp = playterm_net::RdpSettings { gateway: gateway.into(), gateway_user: gateway_user.into(), ..Default::default() };
        SessionProfile {
            id: "r".into(),
            protocol: Protocol::Rdp,
            host: "desk01".into(),
            port: 3389,
            username: "ops".into(),
            rdp,
            ..SessionProfile::new().unwrap()
        }
    }

    #[test]
    fn a_new_or_changed_rd_gateway_does_not_get_the_saved_password() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = playterm_config::Vault::new(dir.path().join("vault.bin"));
        vault.create().unwrap();
        let direct = rdp_site("", "");
        assert_eq!(vault_target(&direct), "rdp://ops@desk01:3389", "direct sites keep their target");
        vault.set("r", &vault_target(&direct), "s3cret").unwrap();
        assert!(bound_secret(&vault, &direct).is_ok());
        // A gateway added to the file afterwards, or a gateway user cleared to fall back on the
        // site's account: the password would go to the gateway.
        assert!(bound_secret(&vault, &rdp_site("gw.example", "")).is_err());

        let approved = rdp_site("gw.example", "");
        vault.set("r", &vault_target(&approved), "s3cret").unwrap();
        assert!(bound_secret(&vault, &approved).is_ok());
        // The same gateway written another way.
        for same in ["GW.example", " gw.example:443 ", "gw.example:443"] {
            assert!(bound_secret(&vault, &rdp_site(same, "")).is_ok(), "{same:?}");
        }
        for changed in [rdp_site("other.example", ""), rdp_site("gw.example:8443", ""), rdp_site("", "")] {
            assert!(bound_secret(&vault, &changed).is_err(), "{:?}", changed.rdp);
        }

        // Its own gateway account, then back to the site's: the password would go to the gateway.
        let own = rdp_site("gw.example", "gwuser");
        vault.set("r", &vault_target(&own), "s3cret").unwrap();
        assert!(bound_secret(&vault, &own).is_ok());
        assert!(bound_secret(&vault, &rdp_site("gw.example", "")).is_err());
        assert!(bound_secret(&vault, &rdp_site("gw.example", "other")).is_err());
    }

    #[test]
    fn gateway_endpoints_compare_with_their_port() {
        assert_eq!(super::super::gateway_endpoint("GW.Example"), "gw.example:443");
        assert_eq!(super::super::gateway_endpoint("gw.example:8443"), "gw.example:8443");
        assert_eq!(super::super::gateway_endpoint("[::1]:8443"), "[::1]:8443");
        assert_eq!(super::super::gateway_endpoint("[::1]"), "[::1]:443");
        assert!(!may_bind_unbound(&rdp_site("gw.example", "")));
        assert!(may_bind_unbound(&rdp_site("", "")));
    }
}
