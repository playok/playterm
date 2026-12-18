//! Host keys on record for a host: the app's own known_hosts (read and written) plus OpenSSH's
//! files (`~/.ssh/known_hosts`, the system `ssh_known_hosts`), which are only ever read, so a
//! server already trusted with OpenSSH is not asked about again.

use std::path::{Path, PathBuf};

use russh::keys::PublicKey;
use russh::keys::known_hosts;
use russh::keys::ssh_key::known_hosts::KnownHosts;

/// A key recorded for the host, with where it is written down.
pub(crate) struct Recorded {
    pub path: PathBuf,
    pub line: usize,
    pub key: PublicKey,
}

/// Every key recorded for `host`:`port`. The app's file must be readable (an error stops the
/// check); a missing or unreadable OpenSSH file, or a line in it that cannot be parsed, is
/// skipped: it can only make the app ask, never trust.
pub(crate) fn recorded(own: &Path, openssh: &[PathBuf], host: &str, port: u16) -> anyhow::Result<Vec<Recorded>> {
    let mut keys: Vec<Recorded> = known_hosts::known_host_keys_path(host, port, own)?
        .into_iter()
        .map(|(line, key)| Recorded { path: own.to_owned(), line, key })
        .collect();
    for path in openssh {
        let Some(text) = read_openssh(path) else { continue };
        keys.extend(parse(&text, host, port).into_iter().map(|(line, key)| Recorded { path: path.clone(), line, key }));
    }
    Ok(keys)
}

/// The OpenSSH file text, for the CA and revocation markers in it (empty when unreadable).
pub(crate) fn openssh_text(openssh: &[PathBuf]) -> String {
    openssh.iter().filter_map(|path| read_openssh(path)).collect::<Vec<_>>().join("\n")
}

/// An OpenSSH known_hosts file's text, or `None` when it is missing or unreadable or, on Windows,
/// when someone other than SYSTEM, Administrators or the current user could have changed it:
/// `%ProgramData%\ssh` may not exist, and any local account can create it there with a CA or a
/// key of its own. A skipped file only makes the app ask; it never adds trust.
pub(crate) fn read_openssh(path: &Path) -> Option<String> {
    secure::read(path)
}

#[cfg(not(windows))]
mod secure {
    /// `/etc/ssh` is root's, and `~/.ssh` is the user's own.
    pub(super) fn read(path: &std::path::Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
}

#[cfg(windows)]
mod secure {
    use std::ffi::OsString;
    use std::fs::File;
    use std::io::Read as _;
    use std::os::windows::ffi::OsStringExt as _;
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::os::windows::io::AsRawHandle as _;
    use std::path::{Path, PathBuf};
    use std::ptr::{addr_of, null_mut};

    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, GENERIC_ALL, GENERIC_WRITE, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetTokenInformation, INHERIT_ONLY_ACE, IsWellKnownSid,
        OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser, WinBuiltinAdministratorsSid,
        WinLocalSystemSid,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_APPEND_DATA, FILE_DELETE_CHILD, FILE_FLAG_BACKUP_SEMANTICS, FILE_NAME_NORMALIZED, FILE_WRITE_ATTRIBUTES,
        FILE_WRITE_DATA, FILE_WRITE_EA, GetFinalPathNameByHandleW, VOLUME_NAME_DOS, WRITE_DAC, WRITE_OWNER,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
    const ACCESS_DENIED_ACE_TYPE: u8 = 1;
    /// Rights that let an account change the file's text, replace it (in the folder) or take it over.
    const WRITE_ACCESS: u32 = FILE_WRITE_DATA
        | FILE_APPEND_DATA
        | FILE_WRITE_EA
        | FILE_WRITE_ATTRIBUTES
        | FILE_DELETE_CHILD
        | DELETE
        | WRITE_DAC
        | WRITE_OWNER
        | GENERIC_WRITE
        | GENERIC_ALL;

    /// The file's text when it and the folder it really is in (links followed) are owned by
    /// SYSTEM, Administrators or the current user and only they may write to, replace or
    /// re-permission them, as OpenSSH for Windows requires of its own files. The file is opened
    /// once: its permissions are checked on that handle and the text is read from it, so a link
    /// switched after the check cannot bring in another file. Anything that cannot be checked
    /// counts as unsafe.
    pub(super) fn read(path: &Path) -> Option<String> {
        // TOKEN_USER and the SID it points to, aligned for both.
        let mut token_user = [0u64; 16];
        let user = current_user(&mut token_user)?;
        let mut file = File::open(path).ok()?;
        if !secured(file.as_raw_handle(), user) {
            return None;
        }
        let folder = final_path(&file)?.parent()?.to_owned();
        let folder = std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(folder).ok()?;
        if !secured(folder.as_raw_handle(), user) {
            return None;
        }
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        Some(text)
    }

    /// Where the open file really is, links resolved.
    fn final_path(file: &File) -> Option<PathBuf> {
        let mut buffer = vec![0u16; 512];
        loop {
            // SAFETY: `buffer` is writable for the length given; the handle is open.
            let len = unsafe {
                GetFinalPathNameByHandleW(
                    file.as_raw_handle(),
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
                )
            } as usize;
            if len == 0 {
                return None;
            }
            if len < buffer.len() {
                return Some(PathBuf::from(OsString::from_wide(&buffer[..len])));
            }
            // Too small: `len` is the size needed, terminator included.
            buffer.resize(len, 0);
        }
    }

    fn current_user(buffer: &mut [u64; 16]) -> Option<PSID> {
        let mut token: HANDLE = null_mut();
        // SAFETY: the pseudo handle of this process needs no closing; `token` is written on success.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return None;
        }
        let mut len = 0;
        // SAFETY: `buffer` is writable for the size given and aligned for TOKEN_USER; `token` is
        // open and closed right after.
        let ok = unsafe {
            let ok = GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), size_of_val(buffer) as u32, &mut len);
            CloseHandle(token);
            ok
        };
        // SAFETY: on success the buffer starts with a TOKEN_USER whose SID points into the buffer.
        (ok != 0).then(|| unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid })
    }

    /// SYSTEM, Administrators or the current user.
    fn trusted(sid: PSID, user: PSID) -> bool {
        // SAFETY: both are valid SIDs for the duration of the call.
        unsafe {
            IsWellKnownSid(sid, WinLocalSystemSid) != 0 || IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0 || EqualSid(sid, user) != 0
        }
    }

    fn secured(handle: HANDLE, user: PSID) -> bool {
        let (mut owner, mut dacl, mut descriptor): (PSID, *mut ACL, PSECURITY_DESCRIPTOR) = (null_mut(), null_mut(), null_mut());
        // SAFETY: the handle is open with read access (READ_CONTROL); the outputs point into
        // `descriptor`, freed below.
        let status = unsafe {
            GetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut descriptor,
            )
        };
        if status != ERROR_SUCCESS {
            return false;
        }
        // A missing DACL grants everyone full access.
        let ok = trusted(owner, user) && !dacl.is_null() && {
            // SAFETY: `dacl` is a valid ACL inside `descriptor`.
            let count = unsafe { (*dacl).AceCount };
            (0..u32::from(count)).all(|index| {
                let mut ace = null_mut();
                // SAFETY: `index` is below the ACE count; the ACE lives inside `descriptor`.
                if unsafe { GetAce(dacl, index, &mut ace) } == 0 {
                    return false;
                }
                let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
                // SAFETY: every ACE starts with an ACE_HEADER; the allowed ACE layout is read
                // only for that type.
                let header = unsafe { (*ace).Header };
                if u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0 || header.AceType == ACCESS_DENIED_ACE_TYPE {
                    return true;
                }
                if header.AceType != ACCESS_ALLOWED_ACE_TYPE {
                    // Object or callback ACEs do not belong on these files: refuse rather than guess.
                    return false;
                }
                // SAFETY: an allowed ACE holds its mask and then its SID.
                let (mask, sid) = unsafe { ((*ace).Mask, addr_of!((*ace).SidStart).cast_mut().cast()) };
                mask & WRITE_ACCESS == 0 || trusted(sid, user)
            })
        };
        // SAFETY: `descriptor` was allocated by GetSecurityInfo and is not used after this.
        unsafe { LocalFree(descriptor) };
        ok
    }
}

/// The OpenSSH name for the host: lower case (as `ssh` writes and hashes it), with the port in
/// brackets unless it is 22.
pub(crate) fn openssh_target(host: &str, port: u16) -> String {
    let host = host.to_ascii_lowercase();
    if port == 22 { host } else { format!("[{host}]:{port}") }
}

/// Plain key lines of an OpenSSH known_hosts text matching the host (markers are not keys).
fn parse(text: &str, host: &str, port: u16) -> Vec<(usize, PublicKey)> {
    let target = openssh_target(host, port);
    text.lines()
        .enumerate()
        .filter_map(|(index, raw)| {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('@') {
                return None;
            }
            // OpenSSH separates fields by any blanks; the parser wants single spaces.
            let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
            let entry = KnownHosts::new(&line).next()?.ok()?;
            crate::host_certificate::matches_host(entry.host_patterns(), &target).then(|| (index + 1, entry.public_key().clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hmac::{Hmac, KeyInit as _, Mac as _};
    use russh::keys::{Algorithm, PrivateKey};
    use sha1::Sha1;

    fn key() -> PublicKey {
        PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap().public_key().clone()
    }

    fn hashed(name: &str) -> String {
        use base64::Engine as _;
        let salt = b"test-only-salt-20b!!";
        let hash = Hmac::<Sha1>::new_from_slice(salt).unwrap().chain_update(name.as_bytes()).finalize().into_bytes();
        let b64 = base64::engine::general_purpose::STANDARD;
        format!("|1|{}|{}", b64.encode(salt), b64.encode(hash))
    }

    #[test]
    fn matches_plain_hashed_port_and_pattern_entries() {
        let (a, b, c, d) = (key(), key(), key(), key());
        let text = format!(
            "# comment\n\
             db.example,10.0.0.5 {a}\n\
             {hashed}\t{b} hashed\n\
             *.corp,!secret.corp {c}\n\
             [db.example]:2222 {d}\n\
             @revoked db.example {d}\n\
             @cert-authority db.example {d}\n\
             db.example ssh-ed25519 not-base64\n\
             garbage\n",
            a = a.to_openssh().unwrap(),
            b = b.to_openssh().unwrap(),
            c = c.to_openssh().unwrap(),
            d = d.to_openssh().unwrap(),
            hashed = hashed("db.example"),
        );
        let keys = |host, port| {
            parse(&text, host, port)
                .into_iter()
                .map(|(line, key)| (line, key.fingerprint(Default::default()).to_string()))
                .collect::<Vec<_>>()
        };
        let fp = |k: &PublicKey| k.fingerprint(Default::default()).to_string();
        assert_eq!(keys("db.example", 22), [(2, fp(&a)), (3, fp(&b))]);
        assert_eq!(keys("DB.Example", 22), [(2, fp(&a)), (3, fp(&b))], "OpenSSH matches host names in lower case");
        assert_eq!(keys("10.0.0.5", 22), [(2, fp(&a))]);
        assert_eq!(keys("db.example", 2222), [(5, fp(&d))], "markers are not plain keys");
        assert_eq!(keys("web.corp", 22), [(4, fp(&c))]);
        assert!(keys("secret.corp", 22).is_empty());
        assert!(keys("db.example.attacker", 22).is_empty());
    }

    #[test]
    fn missing_openssh_files_are_skipped_but_the_app_file_still_counts() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("known_hosts");
        let openssh = dir.path().join("openssh_known_hosts");
        let (mine, theirs) = (key(), key());
        std::fs::write(&own, format!("host.example {}\n", mine.to_openssh().unwrap())).unwrap();
        let missing = dir.path().join("missing");
        assert_eq!(recorded(&own, &[missing.clone(), openssh.clone()], "host.example", 22).unwrap().len(), 1);
        std::fs::write(&openssh, format!("host.example {}\n", theirs.to_openssh().unwrap())).unwrap();
        let keys = recorded(&own, &[missing, openssh.clone()], "host.example", 22).unwrap();
        assert_eq!(keys.iter().map(|k| (k.path.clone(), k.line)).collect::<Vec<_>>(), [(own, 1), (openssh, 1)]);
        assert_eq!(keys[1].key.key_data(), theirs.key_data());
    }

    #[cfg(windows)]
    #[test]
    fn windows_skips_files_other_accounts_may_change() {
        let grant = |path: &Path| {
            // BUILTIN\Users: any local account.
            let status = std::process::Command::new("icacls").arg(path).args(["/grant", "*S-1-5-32-545:(W)"]).output().unwrap();
            assert!(status.status.success(), "{status:?}");
        };
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("ssh");
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("ssh_known_hosts");
        std::fs::write(&file, "host.example").unwrap();
        assert_eq!(read_openssh(&file).as_deref(), Some("host.example"), "the user's own file is read");

        // Another account could replace the file through its folder.
        grant(&folder);
        assert_eq!(read_openssh(&file), None);

        let other = dir.path().join("other");
        std::fs::create_dir(&other).unwrap();
        let file = other.join("ssh_known_hosts");
        std::fs::write(&file, "host.example").unwrap();
        // Another account could write to the file itself.
        grant(&file);
        assert_eq!(read_openssh(&file), None);

        // A junction is followed: the folder the file really is in is checked.
        let open = dir.path().join("open");
        std::fs::create_dir(&open).unwrap();
        std::fs::write(open.join("ssh_known_hosts"), "host.example").unwrap();
        grant(&open);
        let link = dir.path().join("link");
        let status = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(&link).arg(&open).output().unwrap();
        assert!(status.status.success(), "{status:?}");
        assert_eq!(read_openssh(&link.join("ssh_known_hosts")), None);
    }
}
