use super::*;
#[derive(Clone, Copy, Debug)]
pub struct Disk {
    pub total: u64,
    pub used: u64,
    pub free: u64,
}
#[cfg(any(unix, test))]
fn parse(s: &str) -> Option<Disk> {
    let mut fields = s.lines().nth(1)?.split_whitespace().skip(1);
    let mut bytes = || fields.next()?.parse::<u64>().ok()?.checked_mul(1024);
    let d = Disk {
        total: bytes()?,
        used: bytes()?,
        free: bytes()?,
    };
    (d.total > 0 && d.free <= d.total && d.used <= d.total).then_some(d)
}
#[cfg(windows)]
pub fn disk(path: &Path) -> Option<Disk> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let dir = if path.is_file() { path.parent()? } else { path };
    if !dir.is_absolute() || !dir.is_dir() {
        return None;
    }
    let name: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: the NUL-terminated UTF-16 buffer lives for the duration of the call.
    let ok =
        unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    if ok == 0 || total == 0 || free > total {
        return None;
    }
    Some(Disk {
        total,
        free,
        used: total - free,
    })
}
#[cfg(unix)]
pub fn disk(path: &Path) -> Option<Disk> {
    if !path.is_absolute() {
        return None;
    }
    let output = Command::new(if Path::new("/bin/df").exists() {
        "/bin/df"
    } else {
        "df"
    })
    .env("LC_ALL", "C")
    .arg("-Pk")
    .arg(path)
    .output()
    .ok()?;
    if !output.status.success() {
        return None;
    }
    parse(&String::from_utf8_lossy(&output.stdout))
}
pub fn root(m: Option<&Value>) -> PathBuf {
    let default = home().map(|h| h.join("models")).unwrap_or_default();
    let override_dir = env::var_os("LMSDECK_MODELS_DIR").map(PathBuf::from);
    if let Some(p) = override_dir
        .as_ref()
        .filter(|p| !p.is_absolute() || !p.is_dir())
    {
        return if p.is_absolute() {
            p.clone()
        } else {
            PathBuf::new()
        };
    }
    if let Some(model) = m {
        let rel = field(model, "path");
        if !rel.is_empty() {
            if Path::new(rel)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            {
                let path = override_dir.as_ref().unwrap_or(&default).join(rel);
                if path.is_absolute() && path.is_file() {
                    return path;
                }
            }
            if let Some(path) = override_dir {
                return path;
            }
            if let Ok(items) = cache() {
                for item in items {
                    let e = &item["entryPoint"];
                    if field(e, "relPath") == rel {
                        let p = PathBuf::from(field(e, "absPath"));
                        if p.is_absolute() && p.is_file() {
                            return p;
                        }
                    }
                }
            }
        }
    }
    if let Some(path) = override_dir {
        return path;
    }
    if let Ok(items) = cache() {
        if let Some(p) = items
            .iter()
            .map(|x| PathBuf::from(field(&x["entryPoint"], "rootAbsolutePath")))
            .find(|p| p.is_absolute() && p.is_dir())
        {
            return p;
        }
    }
    default
}
fn fmt(d: Disk) -> String {
    tr!(
        capacity,
        d.total as f64 / 1e9,
        (d.total - d.free) as f64 / 1e9,
        d.free as f64 / 1e9,
        100. * d.free as f64 / d.total as f64,
        d.used as f64 / 1e9
    )
}
pub fn report(m: Option<&Value>) -> String {
    let mut lines = vec![];
    let home = env::home_dir().unwrap_or_default();
    #[cfg(windows)]
    let system = env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_default();
    #[cfg(unix)]
    let system = PathBuf::from("/");
    for (label, path) in [
        (tr!(storage), root(m)),
        (tr!(system), system),
        (tr!(home), home),
    ] {
        lines.push(format!("{label}  {}", clean(&path.to_string_lossy())));
        lines.push(
            disk(&path)
                .map(fmt)
                .unwrap_or_else(|| tr!(unavailable).into()),
        );
        lines.push(String::new());
    }
    if cfg!(target_os = "macos") {
        lines.push(tr!(apfs).into())
    }
    lines.join("\n")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_volume() {
        let d = parse("header\n/dev/disk3 1000 300 400 43% /Volumes/My SSD").unwrap();
        assert_eq!((d.total, d.used, d.free), (1024000, 307200, 409600));
        assert!(parse("h\ndev 0 0 0").is_none());
        assert!(parse("header\n/dev/x 10 0 12").is_none());
    }
}
