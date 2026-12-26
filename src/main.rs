mod activity;
mod estimate;
mod hub;
mod remote;
mod storage;
mod ui;
use serde_json::Value;
use std::{
    env, fs,
    io::{self, IsTerminal},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
};
use ui::Screen;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").expect("HOME が必要です")).join(".lmstudio")
}

fn lms() -> Command {
    let default = home().join("bin/lms");
    if default.is_file() {
        Command::new(default)
    } else {
        Command::new("lms")
    }
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn query(args: &[&str]) -> Result<Vec<Value>> {
    let out = lms().args(args).arg("--json").output()?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr)
            .trim()
            .to_owned()
            .into());
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}

fn loaded() -> Result<Vec<Value>> {
    Ok(query(&["ps"])?
        .into_iter()
        .filter(|m| m["type"] == "llm" && m["deviceIdentifier"].is_null())
        .collect())
}

fn cache() -> Result<Vec<Value>> {
    let raw: Value =
        serde_json::from_slice(&fs::read(home().join(".internal/model-index-cache.json"))?)?;
    Ok(raw["models"]
        .as_array()
        .ok_or("モデル索引を読めません")?
        .iter()
        .filter(|m| m["domain"] == "llm" && m["sourceDirectoryType"] == "user")
        .cloned()
        .collect())
}

fn cached_list() -> Result<Vec<Value>> {
    let mut models = cache()?;
    models.retain(|m| Path::new(field(&m["entryPoint"], "absPath")).exists());
    for m in &mut models {
        m["modelKey"] = m["defaultIdentifier"].clone();
        m["quantization"] = m["quant"].clone();
        m["maxContextLength"] = m["contextLength"].clone();
        m["path"] = m["entryPoint"]["relPath"].clone();
    }
    Ok(models)
}

fn same(a: &Value, b: &Value) -> bool {
    ["path", "indexedModelIdentifier", "modelKey"]
        .iter()
        .any(|k| !field(a, k).is_empty() && field(a, k) == field(b, k))
}

struct Catalog {
    models: Vec<Value>,
    active: Vec<Value>,
    offline: bool,
}

impl Catalog {
    fn read() -> Result<Self> {
        let data = query(&["ls", "--llm"]).and_then(|list| Ok((list, loaded()?)));
        let (mut models, active, offline) = match data {
            Ok((items, live)) => (items, live, false),
            Err(e) => {
                if !io::stdout().is_terminal() {
                    eprintln!("LM Studio 接続不可: {}", clean(&e.to_string()));
                }
                (cached_list()?, vec![], true)
            }
        };
        models.retain(|m| !field(m, "modelKey").is_empty() && m["deviceIdentifier"].is_null());
        for m in &active {
            if !models.iter().any(|x| same(x, m)) {
                models.push(m.clone())
            }
        }
        models.sort_by_key(|m| {
            (
                !active.iter().any(|x| same(x, m)),
                field(m, "modelKey").to_lowercase(),
            )
        });
        Ok(Self {
            models,
            active,
            offline,
        })
    }
    fn instances(&self, m: &Value) -> Vec<Value> {
        self.active.iter().filter(|x| same(m, x)).cloned().collect()
    }
}

fn choose(t: &mut Screen, items: &[Value], title: &str) -> Result<Value> {
    if items.is_empty() {
        return Err("ロード済みのモデルがありません".into());
    }
    if items.len() == 1 {
        return Ok(items[0].clone());
    }
    let list = items
        .iter()
        .enumerate()
        .map(|(i, m)| {
            format!(
                "{}   {}   {}",
                i + 1,
                clean(field(m, "identifier")),
                clean(field(m, "status"))
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let n = ui::input(t, title, &list)?.parse::<usize>()?;
    Ok(items
        .get(n.wrapping_sub(1))
        .ok_or("番号が範囲外です")?
        .clone())
}
fn execute(cmd: &mut Command) -> Result<()> {
    let (ok, msg) = estimate::capture(cmd)?;
    if !ok {
        return Err(format!("処理失敗  {msg}").into());
    }
    Ok(())
}
fn safe_arg(s: &str) -> Result<&str> {
    if s.is_empty() || s.starts_with('-') || clean(s) != s {
        return Err("不正なモデル指定です".into());
    }
    Ok(s)
}

fn idle(m: &Value) -> Result<()> {
    if m["status"] != "idle" || m["queued"].as_u64() != Some(0) {
        return Err(format!(
            "{}  {}\n通常解放を中止しました。w 接続元確認 / F 強制解放",
            clean(field(m, "identifier")),
            activity::state(m)
        )
        .into());
    }
    Ok(())
}

fn current_instance(m: &Value) -> Result<Value> {
    let id = safe_arg(field(m, "identifier"))?;
    let mut live = loaded()?.into_iter().filter(|x| x["identifier"] == id);
    let current = live.next().ok_or("解放対象はすでにありません")?;
    if live.next().is_some()
        || !same(&current, m)
        || [
            "path",
            "modelKey",
            "indexedModelIdentifier",
            "parallel",
            "contextLength",
        ]
        .iter()
        .any(|k| current[*k] != m[*k])
    {
        return Err("対象または設定が変わりました。再確認してください".into());
    }
    Ok(current)
}

fn unload(m: &Value, force: bool) -> Result<()> {
    let current = current_instance(m)?;
    let id = safe_arg(field(&current, "identifier"))?;
    if !force {
        idle(&current)?;
    }
    execute(lms().args(["unload", id]))?;
    if loaded()?.iter().any(|x| x["identifier"] == id) {
        return Err("解放を確認できません".into());
    }
    Ok(())
}

fn default_context(m: &Value, max: u64) -> u64 {
    let rel = Path::new(field(m, "path"));
    if rel
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        let p = home()
            .join(".internal/user-concrete-model-default-config")
            .join(format!("{}.json", rel.display()));
        if let Some(n) = fs::read(p)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| {
                v["load"]["fields"]
                    .as_array()?
                    .iter()
                    .find(|x| x["key"] == "llm.load.contextLength")?["value"]
                    .as_u64()
            })
            .filter(|n| *n > 0 && *n <= max)
        {
            return n;
        }
    }
    max.min(262144)
}
fn load_cmd(m: &Value, ctx: u64, parallel: u64, id: &str) -> Result<Command> {
    let mut cmd = lms();
    cmd.args([
        "load",
        safe_arg(field(m, "modelKey"))?,
        "-c",
        &ctx.to_string(),
        "--parallel",
        &parallel.to_string(),
    ]);
    if !id.is_empty() {
        cmd.args(["--identifier", safe_arg(id)?]);
    }
    Ok(cmd)
}

fn load(t: &mut Screen, m: &Value, old: Option<&Value>, estimate: bool) -> Result<()> {
    ui::busy(t, "稼働状態を確認中", field(m, "modelKey"))?;
    let running = loaded()?;
    let current = if let Some(x) = old {
        Some(
            running
                .iter()
                .find(|p| p["identifier"] == x["identifier"] && same(p, x))
                .ok_or("稼働状態が変わりました。もう一度選択してください")?,
        )
    } else {
        None
    };
    let old = current;
    let prior = old.filter(|p| same(p, m));
    let max = m["maxContextLength"]
        .as_u64()
        .filter(|n| *n > 0)
        .unwrap_or(262144);
    let mut draft = None;
    let mut previous = None;
    let (ctx, parallel, ambiguous) = loop {
        let Some((ctx, parallel)) = ui::settings(t, m, prior, max, estimate, draft)? else {
            return Ok(());
        };
        ui::busy(t, "メモリを見積もり中", field(m, "modelKey"))?;
        let candidate = estimate::Estimate::get(m, ctx, parallel)?;
        if let Some(p) = old {
            if previous.is_none() {
                if let (Some(n), Some(k)) = (p["contextLength"].as_u64(), p["parallel"].as_u64()) {
                    previous = estimate::Estimate::get(p, n, k).ok();
                }
            }
        }
        let review = ui::Review {
            model: m,
            old,
            ctx,
            parallel,
            previous: previous.as_ref(),
            candidate: &candidate,
            estimate,
        };
        match review.show(t)? {
            ui::Decision::Edit => draft = Some((ctx, parallel)),
            ui::Decision::Cancel => return Ok(()),
            ui::Decision::Apply => break (ctx, parallel, candidate.ambiguous),
        }
    };
    let id = prior.map(|x| field(x, "identifier")).unwrap_or("");
    let mut cmd = load_cmd(m, ctx, parallel, id)?;
    if ambiguous {
        let check = estimate::Estimate::get(m, ctx, parallel)?;
        if !check.success || !check.ambiguous {
            return Err("モデル選択が変わりました。再確認してください".into());
        }
        cmd.arg("--yes");
    }
    if let Some(ms) = prior
        .and_then(|x| x["ttlMs"].as_u64())
        .filter(|ms| *ms >= 1000)
    {
        cmd.args(["--ttl", &(ms / 1000).to_string()]);
    }
    if let Some(p) = old {
        idle(&current_instance(p)?)?;
        ui::busy(t, "旧モデルを解放中", field(p, "identifier"))?;
        unload(p, false)?;
    }
    ui::busy(t, "ロード中", field(m, "modelKey"))?;
    if let Err(e) = execute(&mut cmd) {
        if let Some(p) = old {
            let live = loaded()?;
            if !live
                .iter()
                .any(|x| same(x, p) || same(x, m) || x["identifier"] == p["identifier"])
            {
                ui::busy(t, "ロード失敗 · 元の設定を復旧中", field(p, "identifier"))?;
                let mut restore = load_cmd(
                    p,
                    p["contextLength"]
                        .as_u64()
                        .ok_or("元の設定を取得できません")?,
                    p["parallel"].as_u64().unwrap_or(1),
                    field(p, "identifier"),
                )?;
                if let Some(ms) = p["ttlMs"].as_u64().filter(|ms| *ms >= 1000) {
                    restore.args(["--ttl", &(ms / 1000).to_string()]);
                }
                if estimate::Estimate::get(
                    p,
                    p["contextLength"].as_u64().unwrap_or_default(),
                    p["parallel"].as_u64().unwrap_or(1),
                )?
                .ambiguous
                {
                    restore.arg("--yes");
                }
                execute(&mut restore)?;
                return Err(format!("{e}\n元のモデルを再ロードしました").into());
            }
        }
        return Err(e);
    }
    if !loaded()?.iter().any(|x| {
        same(x, m)
            && x["contextLength"] == ctx
            && x["parallel"] == parallel
            && (id.is_empty() || x["identifier"] == id)
    }) {
        return Err("指定値との一致を確認できません。再読込して状態を確認してください".into());
    }
    ui::notice(
        t,
        "ロード確認済み",
        &format!("{}    {ctx} tokens    ×{parallel}", field(m, "modelKey")),
    )
}

// Only trash directories whose complete contents match the local model index.
fn removal_plan(m: &Value) -> Result<Vec<PathBuf>> {
    let entries = cache()?;
    let item = entries
        .iter()
        .find(|v| {
            let path = field(&v["entryPoint"], "relPath");
            !path.is_empty()
                && (path == field(m, "path") || path == field(m, "indexedModelIdentifier"))
        })
        .ok_or("索引のファイルと照合できません。LM StudioのLibraryで確認してください")?;
    let root = home().join("models").canonicalize()?;
    let dir = PathBuf::from(field(item, "containingDirAbsolutePath"));
    if dir.canonicalize()? != dir || dir.parent().and_then(Path::parent) != Some(root.as_path()) {
        return Err("標準のモデル保存先以外は対象外です".into());
    }
    let files = item["selfFiles"].as_array().ok_or("構成ファイル不明")?;
    if files.is_empty() {
        return Err("空のモデルです".into());
    }
    let mut expected = Vec::new();
    let mut links = 1;
    for file in files {
        let path = PathBuf::from(field(file, "absPath"));
        let meta = path.symlink_metadata()?;
        if path.parent() != Some(&dir) || !meta.is_file() || file["sizeBytes"] != meta.len() {
            return Err("ファイル構成が変わっています".into());
        }
        links = links.max(meta.nlink());
        expected.push((
            path.file_name().ok_or("ファイル名不明")?.to_owned(),
            meta.dev(),
            meta.ino(),
        ));
    }
    expected.sort();
    let mut plan = vec![];
    for entry in fs::read_dir(dir.parent().unwrap())? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let mut contents = vec![];
        for child in fs::read_dir(entry.path())? {
            let child = child?;
            if child.file_name() == ".DS_Store" && child.file_type()?.is_file() {
                continue;
            }
            let meta = child.metadata()?;
            contents.push((child.file_name(), meta.dev(), meta.ino()));
        }
        contents.sort();
        if contents == expected {
            plan.push(entry.path());
        }
    }
    if !plan.contains(&dir) || plan.len() as u64 != links {
        return Err("共有ファイル・別の量子化版・追加ファイルがあるため保護しました。Libraryで確認してください".into());
    }
    plan.sort();
    Ok(plan)
}

fn trash(t: &mut Screen, m: &Value) -> Result<()> {
    let plan = removal_plan(m)?;
    let list = plan
        .iter()
        .map(|x| clean(&x.to_string_lossy()))
        .collect::<Vec<_>>()
        .join("\n");
    if ui::input(
        t,
        "ゴミ箱へ移動",
        &format!("{list}\n上記すべてを移動するには trash と入力"),
    )? != "trash"
    {
        return Ok(());
    }
    if plan != removal_plan(m)? {
        return Err("ファイル構成が変わりました".into());
    }
    for x in loaded()? {
        let path = home().join("models").join(field(&x, "path"));
        if same(&x, m) || plan.iter().any(|dir| path.starts_with(dir)) {
            return Err("ロード中です。先にアンロードしてください".into());
        }
    }
    if cfg!(target_os = "macos") {
        execute(Command::new("/usr/bin/trash").args(&plan))?;
    } else {
        execute(Command::new("/usr/bin/gio").arg("trash").args(&plan))?;
    }
    if plan.iter().any(|p| p.exists()) {
        return Err("一部のフォルダが残っています".into());
    }
    ui::notice(t, "ゴミ箱への移動を確認しました", &list)?;
    Ok(())
}

const HELP: &str = "lmsdeck   LM Studio · SSH TUI
lmsdeck --ssh [user@]host [--list | --who | --disk | --version]
lmsdeck --list   一覧のみ   --who  接続元     --disk   ディスク容量
↑↓ / j k   選択     / 絞り込み（空欄で解除）
Enter  追加ロード / 再設定    s  切り替え（1件を解放）
p  並列数・長さを再設定     e  メモリ見積もり
u  解放    F 強制解放   w 待ち・接続元\ni  インストール    d  ゴミ箱へ
n 新着GGUF   U 更新確認   D ディスク
r  再読込    ?  ヘルプ    q  終了    Ctrl+Z  一時停止 → fg  再開";

fn row(c: &Catalog, m: &Value, width: usize) -> String {
    let active = c.instances(m);
    let state = if c.offline {
        "?".into()
    } else if active.is_empty() {
        "-".into()
    } else {
        active
            .iter()
            .map(|x| {
                format!(
                    "{}x {} {}",
                    x["parallel"],
                    x["contextLength"],
                    clean(field(x, "status"))
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let gb = m["sizeBytes"].as_f64().unwrap_or_default() / 1e9;
    let name = clean(field(m, "modelKey"));
    let quant = clean(field(&m["quantization"], "name"));
    let tail = format!("  {quant:>6} {gb:5.1}G  {state}");
    let n = width.saturating_sub(tail.len() + 4).max(10);
    let label = if name.chars().count() > n {
        format!(
            "{}~{}",
            name.chars().take(n - 7).collect::<String>(),
            name.chars()
                .skip(name.chars().count() - 6)
                .collect::<String>()
        )
    } else {
        name
    };
    format!("{label:n$}{tail}")
}

fn action(t: &mut Screen, b: u8, c: &Catalog, selected: Option<&Value>) -> Result<()> {
    if b == b'D' {
        return ui::notice(t, "ディスク容量", &storage::report(selected));
    }
    if b == b'w' {
        ui::busy(t, "待ち・接続元", "確認中")?;
        return ui::notice(t, "待ち・接続元", &activity::report()?);
    }
    if c.offline {
        return Err("キャッシュ表示中です。LM Studio を起動して r で再接続してください".into());
    }
    if b == b'n' {
        return hub::discover(t);
    }
    if b == b'i' {
        return ui::install(t);
    }
    let m = selected.ok_or("モデルがありません")?;

    let instances = c.instances(m);
    match b {
        b'U' => hub::update(t, m),
        b'e' if instances.len() > 1 => {
            let x = choose(t, &instances, "比較する番号")?;
            load(t, m, Some(&x), true)
        }
        b'e' => load(t, m, instances.first(), true),
        b's' if !instances.is_empty() => Err("すでにロード済みです。p で設定を変更できます".into()),
        b's' if !c.active.is_empty() => {
            let x = choose(t, &c.active, "解放する番号")?;
            load(t, m, Some(&x), false)
        }
        b's' | 10 | 13 if instances.is_empty() => load(t, m, None, false),
        b'p' | 10 | 13 => {
            let x = choose(t, &instances, "変更する番号")?;
            load(t, m, Some(&x), false)
        }
        b'u' | b'F' => {
            let picked = choose(t, &instances, "解放する番号")?;
            let x = current_instance(&picked)?;
            let id = clean(safe_arg(field(&x, "identifier"))?);
            let force = b == b'F';
            let yes = if force {
                let msg=format!("対象  {id}   ×{}   {} ctx\n{}\n生成と待機中の要求が中断される可能性があります。\nこの1件を強制解放するには force と入力",x["parallel"],x["contextLength"],activity::state(&x));
                ui::input(t, "強制アンロード", &msg)? == "force"
            } else {
                idle(&x)?;
                ui::confirm(t, &format!("{id} を解放しますか？"))?
            };
            if yes {
                ui::busy(t, "解放中", &id)?;
                unload(&x, force)?;
                ui::notice(t, "解放済み", &id)?
            }
            Ok(())
        }
        b'd' if instances.is_empty() => trash(t, m),
        b'd' => Err("先にアンロードしてください".into()),
        _ => Ok(()),
    }
}

fn run() -> Result<()> {
    let mut args = env::args().skip(1);
    let arg = args.next();
    if arg.as_deref() == Some("--ssh") {
        return remote::run(&args.collect::<Vec<_>>());
    }
    if args.next().is_some() {
        return Err(HELP.into());
    }
    match arg.as_deref() {
        Some("--disk") => {
            println!("{}", storage::report(None));
            return Ok(());
        }
        Some("--version" | "-V") => {
            println!("lmsdeck {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--who") => {
            println!("{}", activity::report()?);
            return Ok(());
        }
        Some("--list" | "-l") => {
            let c = Catalog::read()?;
            println!(
                "{}  MODEL / QUANT / DISK / PARALLEL × CTX / STATUS",
                if c.offline { "CACHE (?)" } else { "LIVE" }
            );
            for m in &c.models {
                println!("{}", row(&c, m, 100))
            }
            return Ok(());
        }
        Some("-h" | "--help") => {
            println!("{HELP}");
            return Ok(());
        }
        Some(_) => return Err(HELP.into()),
        None if !io::stdin().is_terminal() || !io::stdout().is_terminal() => {
            return Err(HELP.into())
        }
        _ => (),
    }
    ui::dashboard()
}
fn main() {
    if let Err(e) = run() {
        eprintln!("lmsdeck: {e}");
        std::process::exit(1)
    }
}
