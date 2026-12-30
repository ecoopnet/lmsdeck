//! Serialize management commands from cooperating lmsdeck processes. The file
//! stays in place: deleting a locked inode would allow a second writer. Only
//! an 8-byte counter is stored; the OS releases the lock when the handle closes.
use super::*;
use std::{
    fs::{File, OpenOptions, TryLockError},
    hash::{DefaultHasher, Hash, Hasher},
    io::{Read, Seek, Write},
    net::IpAddr,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Local,
    Remote(u64),
}

impl Scope {
    pub fn api(host: &str) -> Self {
        let host = host
            .trim_matches(['[', ']'])
            .trim_end_matches('.')
            .to_ascii_lowercase();
        let host = match host.parse::<IpAddr>() {
            Ok(ip) if ip.to_canonical().is_loopback() => return Self::Local,
            Ok(ip) => ip.to_canonical().to_string(),
            Err(_) if host == "localhost" => return Self::Local,
            Err(_) => host,
        };
        // Group all ports and API prefixes on a host. No URL or credentials
        // are persisted. A hash collision merely serializes two hosts.
        let mut key = DefaultHasher::new();
        host.hash(&mut key);
        Self::Remote(key.finish())
    }

    fn open(self) -> io::Result<File> {
        let name = match self {
            Self::Local => "local.lock".into(),
            Self::Remote(key) => format!("remote-{key:016x}.lock"),
        };
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
            };
            options
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        }
        let f = options.open(directory()?.join(name))?;
        let meta = f.metadata()?;
        if !meta.is_file() || meta.len() > 8 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.uid() != uid() || meta.nlink() != 1 || meta.mode() & 0o077 != 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        Ok(f)
    }

    fn lock(self) -> Result<(File, u64)> {
        let mut file = self.open().map_err(|_| tr!(lock_error))?;
        file.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => tr!(writer_busy),
            TryLockError::Error(_) => tr!(lock_error),
        })?;
        let mut buf = [0; 8];
        if file.metadata().map_err(|_| tr!(lock_error))?.len() != 0 {
            file.read_exact(&mut buf).map_err(|_| tr!(lock_error))?;
        }
        Ok((file, u64::from_le_bytes(buf)))
    }

    // Take a snapshot without holding a lock through the interactive review.
    pub fn prepare(self) -> Result<Ticket> {
        let (_, epoch) = self.lock()?;
        Ok(Ticket { scope: self, epoch })
    }
}

pub struct Ticket {
    scope: Scope,
    epoch: u64,
}

impl Ticket {
    pub fn acquire(self) -> Result<Writer> {
        let (file, epoch) = self.scope.lock()?;
        if self.epoch != epoch {
            return Err(tr!(stale_review).into());
        }
        Ok(Writer { file, epoch })
    }
}

#[must_use]
pub struct Writer {
    file: File,
    epoch: u64,
}

impl Writer {
    // Call once just before the first write. Even an unsuccessful command
    // might have changed the server, so invalidate older reviews up front.
    pub fn mark(&mut self) -> Result<()> {
        self.file
            .rewind()
            .and_then(|_| {
                self.file
                    .write_all(&self.epoch.wrapping_add(1).to_le_bytes())
            })
            .map_err(|_| tr!(lock_error).into())
    }
}

#[cfg(unix)]
fn uid() -> u32 {
    // SAFETY: geteuid has no arguments or pointer preconditions.
    unsafe { libc::geteuid() }
}

#[cfg(unix)]
fn directory() -> io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    // Login shells, GUI terminals and SSH sessions can have different TMPDIRs.
    let dir = Path::new("/tmp").join(format!("lmsdeck-{}", uid()));
    match fs::DirBuilder::new().mode(0o700).create(&dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => (),
    }
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() || meta.uid() != uid() || meta.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}

#[cfg(windows)]
fn directory() -> io::Result<PathBuf> {
    let dir = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(env::temp_dir)
        .join("lmsdeck")
        .join("locks");
    fs::create_dir_all(&dir)?;
    if !dir.symlink_metadata()?.is_dir() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_does_not_queue_or_invalidate_a_canceled_review() {
        let scope = Scope::api("guard-test.invalid");
        let canceled = scope.prepare().unwrap();
        let first = scope.prepare().unwrap();
        let competing = scope.prepare().unwrap();
        let stale = scope.prepare().unwrap();
        drop(canceled.acquire().unwrap());
        let mut writer = first.acquire().unwrap();
        assert!(matches!(competing.acquire(),Err(e) if e.to_string()==tr!(writer_busy)));
        assert!(matches!(scope.prepare(),Err(e) if e.to_string()==tr!(writer_busy)));
        writer.mark().unwrap();
        drop(writer);
        assert!(matches!(stale.acquire(),Err(e) if e.to_string()==tr!(stale_review)));
        drop(scope.prepare().unwrap().acquire().unwrap());
    }

    #[test]
    fn scope_follows_the_host() {
        for host in [
            "127.0.0.1",
            "127.0.0.2",
            "[::1]",
            "[::ffff:127.0.0.1]",
            "LOCALHOST.",
        ] {
            assert_eq!(Scope::api(host), Scope::Local);
        }
        assert_eq!(Scope::api("Studio.EXAMPLE."), Scope::api("studio.example"));
        assert_ne!(Scope::api("other.example"), Scope::api("studio.example"));
        assert_ne!(Scope::api("localhost.example"), Scope::Local);
    }
}
