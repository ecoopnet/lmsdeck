// Public metadata only. No background requests or access to stored credentials.
use super::*;
fn part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.starts_with(['.', '-'])
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
fn repo(s: &str) -> bool {
    s.split_once('/').is_some_and(|(a, b)| part(a) && part(b))
}
fn curl() -> Command {
    let mut c = Command::new("/usr/bin/curl");
    c.args([
        "-q",
        "--fail",
        "--proto",
        "=https",
        "--connect-timeout",
        "8",
    ]);
    c
}
fn metadata(path: &str) -> Result<Value> {
    let r = curl()
        .args(["-sS", "--max-time", "25", "--max-filesize", "8388608"])
        .arg(format!("https://huggingface.co/api/models{path}"))
        .output()?;
    if !r.status.success() {
        return Err(format!(
            "Hugging Face に接続できないか公開情報がありません。i で手動検索できます。\n{}",
            clean(&String::from_utf8_lossy(&r.stderr))
        )
        .into());
    }
    Ok(serde_json::from_slice(&r.stdout)?)
}
pub fn discover(t: &mut Screen) -> Result<()> {
    ui::busy(t, "Hugging Face", "新着 GGUF を取得中")?;
    let data = metadata("?filter=gguf&sort=createdAt&direction=-1&limit=15")?;
    let list: Vec<_> = data
        .as_array()
        .ok_or("形式不明")?
        .iter()
        .filter(|v| repo(field(v, "id")))
        .collect();
    if list.is_empty() {
        return Err("公開 GGUF の候補がありません".into());
    }
    let mut lines = vec!["公開リポジトリ · 作成日順 / 配布者は未検証です".to_string()];
    for (i, m) in list.iter().enumerate() {
        let date = field(m, "createdAt").get(..10).unwrap_or("—");
        lines.push(format!("{:2}  {}  {}", i + 1, clean(date), field(m, "id")));
    }
    lines.push("番号で配布元を選択。量子化版は次の画面で確認".into());
    let n = ui::input(t, "新着 GGUF  ·  Hugging Face", &lines.join("\n"))?;
    if n.is_empty() {
        return Ok(());
    }
    let i = n
        .parse::<usize>()?
        .checked_sub(1)
        .ok_or("番号が範囲外です")?;
    let id = field(list.get(i).ok_or("番号が範囲外です")?, "id");
    ui::download(t, &format!("https://huggingface.co/{id}"))
}
fn hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit())
}
#[derive(Debug)]
struct Revision {
    commit: String,
    hash: String,
    size: u64,
}
fn revision(data: &Value, name: &str) -> Result<Revision> {
    let file = data["siblings"]
        .as_array()
        .and_then(|a| a.iter().find(|x| field(x, "rfilename") == name))
        .ok_or("同名ファイルがありません。i で後継モデルや別の量子化を検索できます")?;
    let hash = field(&file["lfs"], "sha256");
    let commit = field(data, "sha");
    let size = file["lfs"]["size"].as_u64().unwrap_or(0);
    if !hex(hash, 64) || !hex(commit, 40) || size == 0 {
        return Err("照合に必要な公開情報が不足しています".into());
    }
    Ok(Revision {
        commit: commit.into(),
        hash: hash.into(),
        size,
    })
}
fn digest(path: &Path) -> Result<String> {
    let r = Command::new("/usr/bin/openssl")
        .args(["dgst", "-sha256"])
        .arg(path)
        .output()?;
    let hash = String::from_utf8(r.stdout)?
        .split_whitespace()
        .last()
        .unwrap_or("")
        .to_owned();
    if !r.status.success() || !hex(&hash, 64) {
        return Err("SHA-256 を確認できません".into());
    }
    Ok(hash)
}
// A fresh directory and a non-overwriting hard link keep existing weights untouched.
fn filenames(name: &str) -> Result<Vec<String>> {
    let stem = name.strip_suffix(".gguf").ok_or("GGUF のみ対応")?;
    if let Some((left, count)) = stem.rsplit_once("-of-") {
        if count.bytes().all(|b| b.is_ascii_digit()) {
            let (base, idx) = left.rsplit_once('-').ok_or("分割名不明")?;
            let n = count.parse::<usize>()?;
            if count.len() != 5 || idx != "00001" || !(1..=512).contains(&n) || !part(base) {
                return Err("標準の 00001-of-00002 形式の先頭ファイルを指定してください".into());
            }
            return Ok((1..=n)
                .map(|i| format!("{base}-{i:05}-of-{count}.gguf"))
                .collect());
        }
    }
    Ok(vec![name.into()])
}
struct Bundle {
    files: Vec<(String, Revision)>,
    total: u64,
}
impl Bundle {
    fn read(data: &Value, name: &str) -> Result<Self> {
        let mut files = vec![];
        let mut total = 0u64;
        for file in filenames(name)? {
            let rev = revision(data, &file)?;
            total = total.checked_add(rev.size).ok_or("容量が範囲外です")?;
            files.push((file, rev));
        }
        Ok(Self { files, total })
    }
    fn commit(&self) -> &str {
        &self.files[0].1.commit
    }
}
fn fetch(t: &mut Screen, local: &Path, source: &str, bundle: &Bundle) -> Result<()> {
    let root = home().join("models").canonicalize()?;
    if local
        .ancestors()
        .nth(3)
        .ok_or("保存先不明")?
        .canonicalize()?
        != root
    {
        return Err("外部モデルフォルダには i から追加してください".into());
    }
    let (owner, model) = source.split_once('/').ok_or("配布元不明")?;
    let owner_dir = root.join(owner);
    if !owner_dir.exists() {
        fs::create_dir(&owner_dir)?
    }
    if owner_dir.canonicalize()? != owner_dir {
        return Err("保存先がリンクです".into());
    }
    let dest = owner_dir.join(format!("{model}-rev-{}", &bundle.commit()[..12]));
    if storage::disk(&owner_dir).ok_or("容量不明")?.free
        < bundle.total.saturating_add(1_000_000_000)
    {
        return Err("空き不足。モデル容量に加え 1 GB の余裕が必要です".into());
    }
    if dest.exists() {
        return Err("同じリビジョンの保存先が既にあります。既存ファイルは変更しません".into());
    }
    let stage = owner_dir.join(format!(
        ".lmsdeck-{}-{}",
        std::process::id(),
        &bundle.commit()[..12]
    ));
    fs::create_dir(&stage)?;
    let mut created = vec![];
    let result = (|| -> Result<()> {
        for (i, (name, rev)) in bundle.files.iter().enumerate() {
            let tmp = stage.join(format!("{i}.partial"));
            let file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)?;
            created.push(tmp.clone());
            let mut c = curl();
            c.args([
                "--location",
                "--progress-bar",
                "--max-filesize",
                &rev.size.to_string(),
            ])
            .arg(format!(
                "https://huggingface.co/{source}/resolve/{}/{name}",
                rev.commit
            ))
            .stdout(file);
            if !ui::with_shell(t, || c.status())?.success() {
                return Err("ダウンロード失敗".into());
            }
            ui::busy(
                t,
                "検証",
                &format!("SHA-256  {}/{}", i + 1, bundle.files.len()),
            )?;
            if tmp.metadata()?.len() != rev.size || digest(&tmp)? != rev.hash {
                return Err("照合失敗。追加しません".into());
            }
        }
        // Verify every shard before exposing the entry point to LM Studio.
        fs::create_dir(&dest)?;
        let mut links = vec![];
        for (tmp, (name, _)) in created.iter().zip(&bundle.files).rev() {
            let output = dest.join(name);
            if let Err(err) = fs::hard_link(tmp, &output) {
                for path in links {
                    let _ = fs::remove_file(path);
                }
                let _ = fs::remove_dir(&dest);
                return Err(err.into());
            }
            links.push(output)
        }
        Ok(())
    })();
    for tmp in created {
        let _ = fs::remove_file(tmp);
    }
    let _ = fs::remove_dir(&stage);
    result?;
    ui::notice(
        t,
        "配布版を追加しました",
        &format!(
            "{}\n旧版とロード状態は維持しました。必要に応じて LM Studio で再スキャンしてください。",
            clean(&dest.display().to_string())
        ),
    )
}
pub fn update(t: &mut Screen, m: &Value) -> Result<()> {
    let local = storage::root(Some(m));
    let name = local.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if !local.is_file() || !part(name) || !name.ends_with(".gguf") || name.starts_with("mmproj") {
        let key = field(m, "modelKey");
        if ui::confirm(
            t,
            &format!(
                "直接照合できない形式です。LM Studio で別版を検索しますか？\n{}",
                clean(key)
            ),
        )? {
            return ui::download(t, key);
        }
        return Ok(());
    }
    let path = field(m, "path");
    let suggested = path.split('/').take(2).collect::<Vec<_>>().join("/");
    if path.split('/').count() != 3 || name != path.rsplit('/').next().unwrap_or("") {
        return Err(
            "標準の owner/repo/file.gguf 配置に対応しています。i で手動検索してください".into(),
        );
    }
    let suggested = suggested
        .rsplit_once("-rev-")
        .filter(|(_, s)| hex(s, 12))
        .map_or(suggested.as_str(), |(s, _)| s);
    let input=ui::input(t,"公開 GGUF の更新確認",&format!("対象  {name}\n推定配布元  {}\nEnter で上の公開リポジトリ名を Hugging Face に送信。\n変更する場合は owner/repo を入力。Esc で中止。\n同サイズの場合、ローカルファイル全体を読み取ります。",clean(suggested)))?;
    let source = if input.is_empty() {
        suggested
    } else {
        input.as_str()
    };
    if !repo(source) {
        return Err("owner/repo を指定してください".into());
    }
    ui::busy(t, "更新確認", "公開情報を照合中")?;
    let data = metadata(&format!("/{source}?blobs=true"))?;
    let bundle = Bundle::read(&data, name)?;
    let mut size = 0u64;
    let mut same = true;
    let n = bundle.files.len();
    for (i, (file, rev)) in bundle.files.iter().enumerate() {
        let path = local.with_file_name(file);
        let info = path.symlink_metadata()?;
        if !info.is_file() {
            return Err("通常ファイルのみ照合できます".into());
        }
        size = size.checked_add(info.len()).ok_or("容量が範囲外です")?;
        if info.len() != rev.size {
            same = false
        }
        if same {
            ui::busy(
                t,
                "更新確認",
                &format!("ローカルの SHA-256 を計算中  {}/{n}", i + 1),
            )?;
            same = digest(&path)? == rev.hash;
        }
    }
    if same {
        return ui::notice(t, "一致", "配布元の現行版と一致しています");
    }
    let message=format!(
        "内容が異なります。新旧の順序は不明です。\n{source} / {name}\ncommit {}\n手元 {:.2} GB → 配布元 {:.2} GB ({n} ファイル)\n旧版を残して別フォルダに追加しますか？\nGGUF 本体のみ。画像アダプタなどは含みません。",
        bundle.commit(),size as f64/1e9,bundle.total as f64/1e9);
    if ui::confirm(t, &message)? {
        fetch(t, &local, source, &bundle)?
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shards() {
        let names = filenames("Q4-00001-of-00003.gguf").unwrap();
        assert_eq!(names.len(), 3);
        assert_eq!(names[2], "Q4-00003-of-00003.gguf");
        assert!(filenames("Q4-00002-of-00003.gguf").is_err());
        assert!(filenames("Q4-00001-of-99999.gguf").is_err());
    }
    #[test]
    fn trusted_paths() {
        assert!(repo("owner/repo-1.5"));
        for s in ["../x", "a/..", "x/y/z", "x/q?", "-a/b", "a/%2f"] {
            assert!(!repo(s))
        }
    }
    #[test]
    fn exact_file() {
        let mut m = serde_json::json!({"sha":"b".repeat(40),"siblings":[{"rfilename":"x.gguf","lfs":{"sha256":"a".repeat(64),"size":42}}]});
        assert_eq!(revision(&m, "x.gguf").unwrap().size, 42);
        assert!(revision(&m, "y.gguf").is_err());
        m["sha"] = Value::Null;
        assert!(revision(&m, "x.gguf").is_err());
    }
}
