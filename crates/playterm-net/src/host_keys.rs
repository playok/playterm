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
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        keys.extend(parse(&text, host, port).into_iter().map(|(line, key)| Recorded { path: path.clone(), line, key }));
    }
    Ok(keys)
}

/// The OpenSSH file text, for the CA and revocation markers in it (empty when unreadable).
pub(crate) fn openssh_text(openssh: &[PathBuf]) -> String {
    openssh.iter().filter_map(|path| std::fs::read_to_string(path).ok()).collect::<Vec<_>>().join("\n")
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
}
