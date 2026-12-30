//! Native Trash and explicit permanent removal. No recursive deletes, shell
//! expansion, replacing a destination, or fallback from Trash to unlink.
use super::*;
use plan::{directory_id, Snapshot};
use std::{
    ffi::CString,
    os::unix::{ffi::OsStrExt, fs::DirEntryExt},
    time::SystemTime,
};

/// An existence check followed by std::fs::rename can replace a folder that
/// LM Studio recreated in between, even if it was empty.
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    #[cfg(target_os = "macos")]
    // SAFETY: Both paths are valid NUL-terminated buffers for this call.
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    #[cfg(target_os = "linux")]
    // SAFETY: Use the kernel interface for both glibc and musl. The path
    // buffers live through the call and AT_FDCWD is valid for absolute paths.
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let result = {
        let _ = (from, to);
        -1
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn trash(plan: &Plan) -> Result<()> {
    if cfg!(target_os = "macos") {
        execute(Command::new("/usr/bin/trash").arg(&plan.dir))?;
    } else {
        execute(Command::new("/usr/bin/gio").arg("trash").arg(&plan.dir))?;
    }
    if !matches!(plan.dir.symlink_metadata(), Err(error) if error.kind()==io::ErrorKind::NotFound) {
        return Err(tr!(folders_left).into());
    }
    Ok(())
}

fn trash_root() -> Result<PathBuf> {
    let base = env::home_dir()
        .filter(|p| p.is_absolute())
        .ok_or(tr!(need_home))?;
    Ok(if cfg!(target_os = "macos") {
        base.join(".Trash")
    } else {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| base.join(".local/share"))
            .join("Trash/files")
    })
}

// Files can be renamed by the desktop when there is a collision. Only use
// the saved device + inode, then verify the entire saved manifest again.
fn locate(plan: &Plan, root: &Path) -> Result<PathBuf> {
    directory_id(root)?;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.ino() != plan.snapshot.id.1 {
            continue;
        }
        let candidate = entry.path();
        if directory_id(&candidate).is_ok_and(|id| id == plan.snapshot.id) {
            if Snapshot::read(&candidate)? != plan.snapshot {
                return Err(tr!(files_changed).into());
            }
            return Ok(candidate);
        }
    }
    Err(tr!(undo_missing).into())
}

// Clean up only the matching freedesktop sidecar, never a path read from it.
#[cfg(target_os = "linux")]
fn clean_info(file: &Path, original: &Path) {
    let Some(root) = file.parent().and_then(Path::parent) else {
        return;
    };
    let info = root.join("info");
    if directory_id(&info).is_err() {
        return;
    }
    let Some(name) = file.file_name() else { return };
    let mut sidecar = name.to_os_string();
    sidecar.push(".trashinfo");
    let path = info.join(sidecar);
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= 32768)
    {
        return;
    }
    let Ok(raw) = fs::read_to_string(&path) else {
        return;
    };
    let Some(value) = raw.lines().find_map(|s| s.strip_prefix("Path=")) else {
        return;
    };
    let mut bytes = value.bytes();
    let mut decoded = Vec::new();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let Some(hi) = bytes.next().and_then(|c| (c as char).to_digit(16)) else {
                return;
            };
            let Some(lo) = bytes.next().and_then(|c| (c as char).to_digit(16)) else {
                return;
            };
            decoded.push((hi * 16 + lo) as u8);
        } else {
            decoded.push(b);
        }
    }
    if decoded == original.as_os_str().as_bytes() && file.symlink_metadata().is_err() {
        let _ = fs::remove_file(path);
    }
}

pub(super) fn undo(plan: &Plan, writer: &mut guard::Writer) -> Result<()> {
    if !plan.parent_unchanged() || plan.dir.symlink_metadata().is_ok() {
        return Err(tr!(undo_collision).into());
    }
    let from =
        locate(plan, &trash_root()?).map_err(|e| format!("{}\n{e}", tr!(undo_unavailable)))?;
    writer.mark()?;
    rename_exclusive(&from, &plan.dir).map_err(|e| format!("{}\n{e}", tr!(undo_unavailable)))?;
    #[cfg(target_os = "linux")]
    clean_info(&from, &plan.dir);
    Ok(())
}

pub(super) fn erase(plan: &Plan) -> Result<()> {
    // Take the directory out of the publisher tree atomically. GUI/JIT
    // downloads can recreate the old path without becoming deletion targets.
    let root = plan
        .dir
        .parent()
        .and_then(Path::parent)
        .ok_or(tr!(standard_only))?;
    let id = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_nanos();
    let stage = root.join(format!(".lmsdeck-delete-{}-{id}", std::process::id()));
    rename_exclusive(&plan.dir, &stage)?;
    let mut started = false;
    let result = (|| -> Result<()> {
        // Abort if the GUI opened the model in the last interval or the
        // directory changed in the gap between verification and the rename.
        plan.require_unloaded()?;
        if Snapshot::read(&stage)? != plan.snapshot {
            return Err(tr!(files_changed).into());
        }
        let mut removed = std::collections::BTreeMap::new();
        for file in &plan.snapshot.files {
            if directory_id(&stage)? != plan.snapshot.id {
                return Err(tr!(files_changed).into());
            }
            let path = stage.join(&file.name);
            file.check_before_unlink(&path, &mut removed)?;
            fs::remove_file(&path)?;
            started = true;
        }
        if directory_id(&stage)? != plan.snapshot.id {
            return Err(tr!(files_changed).into());
        }
        fs::remove_dir(&stage)?;
        Ok(())
    })();
    if let Err(error) = result {
        let restored = plan.parent_unchanged()
            && directory_id(&stage).is_ok_and(|id| id == plan.snapshot.id)
            && rename_exclusive(&stage, &plan.dir).is_ok();
        if !started && restored {
            return Err(error);
        }
        let path = if restored { &plan.dir } else { &stage };
        return Err(format!("{}\n{}\n{error}", tr!(erase_incomplete), path.display()).into());
    }
    Ok(())
}
