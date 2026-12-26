use super::*;
#[derive(Clone, Copy, Debug)]
pub struct Disk {
    pub total: u64,
    pub used: u64,
    pub free: u64,
}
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
pub fn disk(path: &Path) -> Option<Disk> {
    let output = Command::new("/bin/df")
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
    let default = home().join("models");
    if let Some(model) = m {
        let rel = field(model, "path");
        if !rel.is_empty() {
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
    if let Ok(items) = cache() {
        if let Some(p) = items
            .iter()
            .map(|x| PathBuf::from(field(&x["entryPoint"], "rootAbsolutePath")))
            .find(|p| p.is_absolute() && p.is_dir())
        {
            return p;
        }
    }
    if default.exists() {
        default
    } else {
        home()
    }
}
fn fmt(d: Disk) -> String {
    format!(
        "総容量 {:.1} GB   空き以外 {:.1} GB   空き {:.1} GB ({:.1}%)\nこのボリュームの使用量 {:.1} GB",
        d.total as f64 / 1e9,
        (d.total-d.free) as f64 / 1e9,
        d.free as f64 / 1e9,
        100. * d.free as f64 / d.total as f64,d.used as f64/1e9
    )
}
pub fn report(m: Option<&Value>) -> String {
    let mut lines = vec![];
    for (label, path) in [
        ("モデル保存先", root(m)),
        ("システム", PathBuf::from("/")),
        (
            "ホーム",
            PathBuf::from(env::var_os("HOME").unwrap_or_default()),
        ),
    ] {
        lines.push(format!("{label}  {}", clean(&path.to_string_lossy())));
        lines.push(disk(&path).map(fmt).unwrap_or_else(|| "取得不可".into()));
        lines.push(String::new());
    }
    lines.push("df のファイルシステム単位。APFS 共有領域・予約分により合計は一致しない場合があります。各行の空きは合算できません。".into());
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
