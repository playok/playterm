//! Minimal SFTP server backed by a local directory, for tests and the `dev_sshd` example.
//! Remote paths are absolute (`/a/b`) and map below `root`; `..` cannot escape it.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::UNIX_EPOCH;

use russh_sftp::protocol::{Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, Status, StatusCode, Version};

/// A deterministic unresponsive read/write request, without stopping the SSH runtime.
#[derive(Default)]
pub struct TransferGate {
    paused: AtomicBool,
    pub block_open: AtomicBool,
    pub refuse_create: AtomicBool,
    pub opened: AtomicUsize,
    pub waiting: AtomicBool,
    wake: tokio::sync::Notify,
}

#[allow(dead_code)]
impl TransferGate {
    pub fn pause(&self) {
        self.waiting.store(false, Ordering::SeqCst);
        self.paused.store(true, Ordering::SeqCst);
    }
    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        self.wake.notify_waiters();
    }
    async fn wait(&self) {
        loop {
            let notified = self.wake.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !self.paused.load(Ordering::SeqCst) {
                return;
            }
            self.waiting.store(true, Ordering::SeqCst);
            notified.await;
        }
    }
}

enum Open {
    File(fs::File),
    /// Directory listing, returned in one batch; `None` once sent.
    Dir(Option<Vec<File>>),
}

pub struct FsHandler {
    root: PathBuf,
    handles: HashMap<SftpHandle, Open>,
    next: u64,
    gate: Option<Arc<TransferGate>>,
}

impl FsHandler {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), handles: HashMap::new(), next: 0, gate: None }
    }

    #[allow(dead_code)]
    pub fn with_transfer_gate(mut self, gate: Option<Arc<TransferGate>>) -> Self {
        self.gate = gate;
        self
    }

    /// The local path for an SFTP path, always inside the root: on Windows a part like
    /// `..\..\x` or `C:\x` would otherwise leave it, so `\` and `:` cannot be part of a name.
    fn real(&self, path: &str) -> PathBuf {
        normalize(path)
            .split('/')
            .filter(|p| !p.is_empty())
            .map(|p| p.replace(['\\', ':'], "_"))
            .fold(self.root.clone(), |acc, part| acc.join(part))
    }

    fn insert(&mut self, open: Open) -> SftpHandle {
        self.next += 1;
        let handle = SftpHandle::from(&self.next.to_string());
        self.handles.insert(handle.clone(), open);
        handle
    }
}

/// Resolves `.` and `..` lexically; the result always starts with `/`.
pub fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    format!("/{}", parts.join("/"))
}

fn attrs(meta: &fs::Metadata) -> FileAttributes {
    #[cfg(unix)]
    let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o7777;
    #[cfg(not(unix))]
    let mode = if meta.is_dir() { 0o755 } else { 0o644 };
    let kind = if meta.is_dir() { 0o040000 | mode } else { 0o100000 | mode };
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as u32);
    FileAttributes { size: Some(meta.len()), permissions: Some(kind), mtime, ..FileAttributes::empty() }
}

fn ok(id: u32) -> Status {
    Status { id, status_code: StatusCode::Ok, error_message: "Ok".into(), language_tag: "en-US".into() }
}

/// Failures to inject: a rename whose target contains the pattern fails, this many more
/// times (tests use names of their own, as they run in parallel).
static RENAME_FAILURES: std::sync::Mutex<Vec<(String, usize)>> = std::sync::Mutex::new(Vec::new());

/// Makes the next `times` renames to a path containing `pattern` fail (as a server error, or a
/// connection gone, would).
#[allow(dead_code)]
pub fn fail_renames(pattern: &str, times: usize) {
    RENAME_FAILURES.lock().unwrap().push((pattern.to_owned(), times));
}

fn injected_rename_failure(to: &str) -> bool {
    let mut failures = RENAME_FAILURES.lock().unwrap();
    match failures.iter_mut().find(|(p, n)| *n > 0 && to.contains(p.as_str())) {
        Some((_, n)) => {
            *n -= 1;
            true
        }
        None => false,
    }
}

fn io_code(e: std::io::Error) -> StatusCode {
    match e.kind() {
        std::io::ErrorKind::NotFound => StatusCode::NoSuchFile,
        std::io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
        _ => StatusCode::Failure,
    }
}

fn stat(path: &Path) -> Result<FileAttributes, StatusCode> {
    fs::metadata(path).map(|m| attrs(&m)).map_err(io_code)
}

impl russh_sftp::server::Handler for FsHandler {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn init(&mut self, _version: u32, _ext: HashMap<String, String>) -> Result<Version, Self::Error> {
        Ok(Version::new())
    }

    async fn realpath(&mut self, id: u32, path: String) -> Result<Name, Self::Error> {
        Ok(Name { id, files: vec![File::dummy(normalize(&path))] })
    }

    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        Ok(Attrs { id, attrs: stat(&self.real(&path))? })
    }

    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        Ok(Attrs { id, attrs: stat(&self.real(&path))? })
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
        match self.handles.get(&handle) {
            Some(Open::File(f)) => Ok(Attrs { id, attrs: f.metadata().map(|m| attrs(&m)).map_err(io_code)? }),
            _ => Err(StatusCode::Failure),
        }
    }

    async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, Self::Error> {
        let mut files = Vec::new();
        for entry in fs::read_dir(self.real(&path)).map_err(io_code)? {
            let entry = entry.map_err(io_code)?;
            let meta = entry.metadata().map_err(io_code)?;
            files.push(File::new(entry.file_name().to_string_lossy(), attrs(&meta)));
        }
        Ok(Handle { id, handle: self.insert(Open::Dir(Some(files))) })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
        match self.handles.get_mut(&handle) {
            Some(Open::Dir(files)) => match files.take() {
                Some(files) => Ok(Name { id, files }),
                None => Err(StatusCode::Eof),
            },
            _ => Err(StatusCode::Failure),
        }
    }

    async fn open(&mut self, id: u32, filename: String, flags: OpenFlags, attrs: FileAttributes) -> Result<Handle, Self::Error> {
        if let Some(gate) = &self.gate
            && gate.block_open.load(Ordering::SeqCst)
        {
            gate.wait().await;
        }
        if let Some(gate) = &self.gate
            && gate.refuse_create.load(Ordering::SeqCst)
            && flags.contains(OpenFlags::EXCLUDE)
        {
            fs::write(self.real(&filename), b"foreign partial file").map_err(io_code)?;
            return Err(StatusCode::Failure);
        }
        let mut options = fs::OpenOptions::new();
        options
            .read(flags.contains(OpenFlags::READ))
            .write(flags.contains(OpenFlags::WRITE))
            .append(flags.contains(OpenFlags::APPEND))
            .truncate(flags.contains(OpenFlags::TRUNCATE));
        // As OpenSSH's: EXCLUDE creates only a new file (O_EXCL, not following a link), with the
        // requested permissions.
        if flags.contains(OpenFlags::EXCLUDE) {
            options.create_new(true);
        } else {
            options.create(flags.contains(OpenFlags::CREATE));
        }
        #[cfg(unix)]
        if let Some(mode) = attrs.permissions {
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode & 0o7777);
        }
        #[cfg(not(unix))]
        let _ = attrs;
        let file = options.open(self.real(&filename)).map_err(io_code)?;
        if let Some(gate) = &self.gate {
            gate.opened.fetch_add(1, Ordering::SeqCst);
        }
        Ok(Handle { id, handle: self.insert(Open::File(file)) })
    }

    async fn read(&mut self, id: u32, handle: SftpHandle, offset: u64, len: u32) -> Result<Data, Self::Error> {
        if let Some(gate) = &self.gate {
            gate.wait().await;
        }
        let Some(Open::File(f)) = self.handles.get_mut(&handle) else { return Err(StatusCode::Failure) };
        f.seek(SeekFrom::Start(offset)).map_err(io_code)?;
        let mut data = vec![0u8; len as usize];
        let n = f.read(&mut data).map_err(io_code)?;
        if n == 0 {
            return Err(StatusCode::Eof);
        }
        data.truncate(n);
        Ok(Data { id, data })
    }

    async fn write(&mut self, id: u32, handle: SftpHandle, offset: u64, data: Vec<u8>) -> Result<Status, Self::Error> {
        if let Some(gate) = &self.gate {
            gate.wait().await;
        }
        let Some(Open::File(f)) = self.handles.get_mut(&handle) else { return Err(StatusCode::Failure) };
        f.seek(SeekFrom::Start(offset)).map_err(io_code)?;
        f.write_all(&data).map_err(io_code)?;
        Ok(ok(id))
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
        self.handles.remove(&handle);
        Ok(ok(id))
    }

    async fn mkdir(&mut self, id: u32, path: String, _a: FileAttributes) -> Result<Status, Self::Error> {
        fs::create_dir(self.real(&path)).map_err(io_code)?;
        Ok(ok(id))
    }

    async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
        fs::remove_dir(self.real(&path)).map_err(io_code)?;
        Ok(ok(id))
    }

    async fn remove(&mut self, id: u32, filename: String) -> Result<Status, Self::Error> {
        fs::remove_file(self.real(&filename)).map_err(io_code)?;
        Ok(ok(id))
    }

    async fn rename(&mut self, id: u32, from: String, to: String) -> Result<Status, Self::Error> {
        if injected_rename_failure(&to) {
            return Err(StatusCode::Failure);
        }
        // Like OpenSSH's sftp-server (SFTP v3): an existing target is not replaced.
        if fs::symlink_metadata(self.real(&to)).is_ok() {
            return Err(StatusCode::Failure);
        }
        fs::rename(self.real(&from), self.real(&to)).map_err(io_code)?;
        Ok(ok(id))
    }

    async fn setstat(&mut self, id: u32, path: String, attrs: FileAttributes) -> Result<Status, Self::Error> {
        #[cfg(unix)]
        if let Some(mode) = attrs.permissions {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(self.real(&path), fs::Permissions::from_mode(mode & 0o7777)).map_err(io_code)?;
        }
        #[cfg(not(unix))]
        let _ = (&path, attrs);
        Ok(ok(id))
    }
}
