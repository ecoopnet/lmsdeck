//! Resolve a CLI selection to one concrete, fully indexed model directory.
//! Hub descriptors are evidence of an alias, never removal targets.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct FileStamp {
    pub name: String,
    dev: u64,
    ino: u64,
    links: u64,
    len: u64,
    modified: (i64, i64),
}

impl FileStamp {
    pub fn check_before_unlink(
        &self,
        path: &Path,
        removed: &mut BTreeMap<(u64, u64), u64>,
    ) -> Result<()> {
        let mut current = Self::read(path)?;
        let n = removed.entry((self.dev, self.ino)).or_default();
        current.links = current.links.saturating_add(*n);
        if current != *self {
            return Err(tr!(files_changed).into());
        }
        *n += 1;
        Ok(())
    }

    pub fn read(path: &Path) -> Result<Self> {
        let meta = path.symlink_metadata()?;
        if !meta.is_file() {
            return Err(tr!(files_changed).into());
        }
        Ok(Self {
            name: path
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| clean(s) == *s)
                .ok_or(tr!(filename))?
                .to_owned(),
            dev: meta.dev(),
            ino: meta.ino(),
            links: meta.nlink(),
            len: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub id: (u64, u64),
    pub files: Vec<FileStamp>,
}

pub(super) fn directory_id(path: &Path) -> Result<(u64, u64)> {
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() {
        return Err(tr!(files_changed).into());
    }
    Ok((meta.dev(), meta.ino()))
}

impl Snapshot {
    pub fn read(dir: &Path) -> Result<Self> {
        let id = directory_id(dir)?;
        let mut files = Vec::new();
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            files.push(
                FileStamp::read(&path).map_err(|_| {
                    format!("{}\n{}", tr!(protected), clean(&path.to_string_lossy()))
                })?,
            );
        }
        files.sort_by(|a, b| a.name.cmp(&b.name));
        if id != directory_id(dir)? {
            return Err(tr!(files_changed).into());
        }
        Ok(Self { id, files })
    }

    // Count an inode once. Space is not released when links survive elsewhere.
    pub fn sizes(&self) -> (u64, u64) {
        let mut counts = BTreeMap::new();
        for f in &self.files {
            if f.name != ".DS_Store" {
                let entry = counts.entry((f.dev, f.ino)).or_insert((0, f));
                entry.0 += 1;
            }
        }
        let (mut unique, mut shared) = (0u64, 0u64);
        for (count, f) in counts.into_values() {
            let n = if count == f.links {
                &mut unique
            } else {
                &mut shared
            };
            *n = n.saturating_add(f.len);
        }
        (unique, shared)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub dir: PathBuf,
    pub snapshot: Snapshot,
    pub model: Value,
    pub hub: bool,
    parent_id: (u64, u64),
    aliases: BTreeSet<String>,
    keys: BTreeSet<String>,
}

fn concrete(v: &Value) -> bool {
    v["sourceDirectoryType"] == "user" && v["domain"] == "llm" && v["deviceIdentifier"].is_null()
}

fn hub(v: &Value) -> bool {
    v["sourceDirectoryType"] == "hub" && v["domain"] == "llm" && v["deviceIdentifier"].is_null()
}

fn entry(v: &Value) -> &str {
    field(&v["entryPoint"], "relPath")
}

fn references(link: &Value, item: &Value) -> bool {
    let original = field(link, "originalIndexedModelIdentifier");
    !original.is_empty()
        && original == entry(item)
        && entry(link) == entry(item)
        && link["entryPoint"]["absPath"] == item["entryPoint"]["absPath"]
        && link["concreteModelDirAbsolutePath"] == item["containingDirAbsolutePath"]
        && same_quant(&link["quant"], &item["quant"])
}

fn ids(v: &Value) -> impl Iterator<Item = &str> {
    let e = &v["entryPoint"];
    [
        field(v, "altIndexedModelIdentifier"),
        field(e, "relPath"),
        field(e, "absPath"),
    ]
    .into_iter()
    .filter(|id| !id.is_empty())
}

fn selected_ids(m: &Value) -> impl Iterator<Item = &str> {
    ["path", "indexedModelIdentifier"]
        .into_iter()
        .map(|k| field(m, k))
        .filter(|s| !s.is_empty())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && clean(id) == id && !id.split('/').any(|s| matches!(s, "." | ".."))
}

fn same_quant(a: &Value, b: &Value) -> bool {
    let (a, b) = (field(a, "name"), field(b, "name"));
    a.is_empty() || b.is_empty() || a.eq_ignore_ascii_case(b)
}

fn compatible(m: &Value, item: &Value) -> bool {
    same_quant(&m["quantization"], &item["quant"])
        && (m["sizeBytes"].is_null()
            || item["sizeBytes"].is_null()
            || m["sizeBytes"] == item["sizeBytes"])
}

fn mismatch(m: &Value) -> String {
    let mut lines = vec![tr!(index_mismatch).to_string(), clean(field(m, "modelKey"))];
    lines.extend(selected_ids(m).map(clean));
    lines.dedup();
    lines.join("\n")
}

impl Plan {
    pub fn read(m: &Value) -> Result<Self> {
        let root = home()?.join("models").canonicalize()?;
        if let Some(custom) = env::var_os("LMSDECK_MODELS_DIR") {
            let path = PathBuf::from(custom);
            if !path.is_absolute() || path.canonicalize()? != root {
                return Err(tr!(standard_only).into());
            }
        }
        Self::resolve(m, &model_index()?, &root)
    }

    pub fn resolve(m: &Value, index: &[Value], root: &Path) -> Result<Self> {
        let selected: Vec<_> = selected_ids(m).collect();
        if selected.is_empty() || selected.iter().any(|s| !valid_id(s)) {
            return Err(mismatch(m).into());
        }
        // Never use fuzzy names, short model keys or size alone as evidence.
        let mut candidates = index.iter().filter(|v| concrete(v)).filter_map(|v| {
            let links: Vec<_> = index
                .iter()
                .filter(|x| hub(x) && references(x, v))
                .collect();
            let direct = |id: &str| ids(v).any(|s| s == id);
            let backed = |id: &str| {
                links
                    .iter()
                    .any(|x| field(x, "indexedModelIdentifier") == id && compatible(m, x))
            };
            let via_hub = selected.iter().any(|s| !direct(s));
            (selected.iter().all(|s| direct(s) || backed(s)) && (via_hub || compatible(m, v)))
                .then_some((v, links, via_hub))
        });
        let (item, links, via_hub) = candidates.next().ok_or_else(|| mismatch(m))?;
        if candidates.next().is_some() {
            return Err(mismatch(m).into());
        }
        let dir = PathBuf::from(field(item, "containingDirAbsolutePath"));
        let e = &item["entryPoint"];
        let first = Path::new(field(e, "absPath"));
        let rel = Path::new(entry(item));
        let alternate = field(item, "altIndexedModelIdentifier");
        let indexed = field(item, "indexedModelIdentifier");
        if (!alternate.is_empty() && (!valid_id(alternate) || root.join(alternate) != dir))
            || (!indexed.is_empty() && indexed != entry(item) && indexed != alternate)
            || (!item["concreteModelDirAbsolutePath"].is_null()
                && item["concreteModelDirAbsolutePath"] != item["containingDirAbsolutePath"])
            || dir.parent().and_then(Path::parent) != Some(root)
            || dir.canonicalize()? != dir
            || dir.to_str().is_none_or(|s| clean(s) != s)
            || !rel
                .components()
                .all(|p| matches!(p, std::path::Component::Normal(_)))
            || rel.as_os_str().is_empty()
            || first.parent() != Some(&dir)
            || (root.join(rel) != first && root.join(rel) != dir)
            || (!e["rootAbsolutePath"].is_null() && Path::new(field(e, "rootAbsolutePath")) != root)
        {
            return Err(
                format!("{}\n{}", tr!(standard_only), clean(&dir.to_string_lossy())).into(),
            );
        }
        // If a different variant also uses this directory, never move it as a unit.
        if index.iter().any(|other| {
            !std::ptr::eq(item, other)
                && other["sourceDirectoryType"] == "user"
                && (other["containingDirAbsolutePath"] == item["containingDirAbsolutePath"]
                    || other["selfFiles"].as_array().is_some_and(|files| {
                        files
                            .iter()
                            .any(|f| Path::new(field(f, "absPath")).starts_with(&dir))
                    }))
        }) {
            return Err(format!("{}\n{}", tr!(protected), dir.display()).into());
        }

        let mut manifest = BTreeMap::new();
        for file in item["selfFiles"].as_array().ok_or(tr!(manifest))? {
            let path = Path::new(field(file, "absPath"));
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or(tr!(filename))?;
            let len = file["sizeBytes"].as_u64().ok_or(tr!(manifest))?;
            if path.parent() != Some(&dir)
                || path != dir.join(name)
                || clean(name) != name
                || manifest.insert(name, len).is_some()
            {
                return Err(tr!(files_modified).into());
            }
        }
        if manifest.is_empty() || !manifest.keys().any(|s| dir.join(s) == first) {
            return Err(tr!(manifest).into());
        }
        let sum = manifest
            .values()
            .try_fold(0u64, |n, v| n.checked_add(*v))
            .ok_or(tr!(manifest))?;
        if (!item["sizeBytes"].is_null() && item["sizeBytes"] != sum)
            || (!e["sizeBytes"].is_null()
                && manifest
                    .get(first.file_name().unwrap().to_str().ok_or(tr!(filename))?)
                    .copied()
                    != e["sizeBytes"].as_u64())
        {
            return Err(tr!(files_modified).into());
        }
        let parent_id = directory_id(dir.parent().unwrap())?;
        let snapshot = Snapshot::read(&dir)?;
        for file in &snapshot.files {
            match manifest.remove(file.name.as_str()) {
                Some(bytes) if bytes == file.len => {}
                None if file.name == ".DS_Store" => {}
                None => {
                    return Err(
                        format!("{}\n{}", tr!(protected), dir.join(&file.name).display()).into(),
                    )
                }
                _ => {
                    return Err(format!(
                        "{}\n{}",
                        tr!(files_modified),
                        dir.join(&file.name).display()
                    )
                    .into())
                }
            }
        }
        if let Some((name, _)) = manifest.first_key_value() {
            return Err(format!("{}\n{}", tr!(files_modified), dir.join(name).display()).into());
        }
        let mut aliases: BTreeSet<String> = ids(item).map(str::to_owned).collect();
        let mut keys = BTreeSet::from([field(m, "modelKey").to_owned()]);
        for link in links.iter().copied().chain([item]) {
            let id = field(link, "indexedModelIdentifier");
            if !id.is_empty() {
                aliases.insert(id.to_owned());
            }
            let key = field(link, "defaultIdentifier");
            if !key.is_empty() {
                keys.insert(key.to_owned());
            }
        }
        Ok(Self {
            dir,
            snapshot,
            model: m.clone(),
            hub: via_hub,
            parent_id,
            aliases,
            keys,
        })
    }

    pub fn parent_unchanged(&self) -> bool {
        let parent = self.dir.parent().unwrap();
        parent.canonicalize().is_ok_and(|p| p == parent)
            && directory_id(parent).is_ok_and(|id| id == self.parent_id)
    }

    // No CLI calls here. Run again after the last status query, immediately
    // before modifying the directory or starting a reviewed reload.
    pub fn verify_files(&self) -> Result<()> {
        if !self.parent_unchanged() || !Snapshot::read(&self.dir).is_ok_and(|s| s == self.snapshot)
        {
            return Err(tr!(files_changed).into());
        }
        Ok(())
    }

    pub fn verify(&self) -> Result<()> {
        transaction::check_model(&connection::installed()?, &self.model)?;
        if self != &Self::read(&self.model)? {
            return Err(tr!(files_changed).into());
        }
        Ok(())
    }

    // Use concrete paths and Hub aliases, even when ps and ls use different
    // keys. Never infer that an unrelated path with a similar key can be unloaded.
    pub fn instances(&self, active: &[Value]) -> Result<Vec<Value>> {
        let mut targets = Vec::new();
        for row in active {
            if selected_ids(row).any(|id| !valid_id(id)) {
                return Err(tr!(changed).into());
            }
            let key = field(row, "modelKey");
            let mut matches = selected_ids(row).map(|id| {
                self.aliases.contains(id)
                    || self
                        .dir
                        .parent()
                        .unwrap()
                        .parent()
                        .unwrap()
                        .join(id)
                        .starts_with(&self.dir)
            });
            let first = matches.next();
            let by_key = self.keys.contains(key);
            // An alias key alone is not a unique selection. The selected
            // CLI key, unlike other aliases, was checked against ls.
            if matches.any(|other| Some(other) != first)
                || (by_key && first == Some(false))
                || (by_key && first.is_none() && row["modelKey"] != self.model["modelKey"])
            {
                return Err(tr!(changed).into());
            }
            if first.unwrap_or(by_key) {
                if !same_quant(&row["quantization"], &self.model["quantization"]) {
                    return Err(tr!(changed).into());
                }
                targets.push(row.clone());
            }
        }
        targets.sort_by(|a, b| field(a, "identifier").cmp(field(b, "identifier")));
        Ok(targets)
    }

    pub fn require_unloaded(&self) -> Result<()> {
        if !self.instances(&loaded()?)?.is_empty() {
            return Err(tr!(loaded_block).into());
        }
        Ok(())
    }
}
