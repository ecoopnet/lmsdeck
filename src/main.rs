include!(concat!(env!("OUT_DIR"), "/messages.rs"));
mod activity;
mod api;
mod connection;
use connection::{home, lms, loaded, Connection, Source};
mod estimate;
mod guard;
mod hub;
mod i18n;
mod remote;
#[cfg(unix)]
mod removal;
mod storage;
mod transaction;
mod ui;
use serde_json::Value;
use std::{
    env, fs,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    process::Command,
};
use ui::Screen;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .collect()
}
fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}
fn number(v: &Value) -> String {
    v.as_u64()
        .map(|n| n.to_string())
        .unwrap_or_else(|| "—".into())
}
fn size(v: &Value) -> String {
    v.as_u64()
        .map(|n| format!("{:.1} GB", n as f64 / 1e9))
        .unwrap_or_else(|| "—".into())
}

fn model_index() -> Result<Vec<Value>> {
    let mut raw: Value =
        serde_json::from_slice(&fs::read(home()?.join(".internal/model-index-cache.json"))?)?;
    Ok(std::mem::take(
        raw.get_mut("models")
            .and_then(Value::as_array_mut)
            .ok_or(tr!(index))?,
    ))
}

fn cache() -> Result<Vec<Value>> {
    Ok(model_index()?
        .into_iter()
        .filter(|m| {
            m["domain"] == "llm"
                && m["sourceDirectoryType"] == "user"
                && m["deviceIdentifier"].is_null()
        })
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
    // A shared short model key can refer to different variants. When both
    // records have a concrete identity it takes precedence over the key.
    for k in ["indexedModelIdentifier", "path", "modelKey"] {
        let (x, y) = (field(a, k), field(b, k));
        if !x.is_empty() && !y.is_empty() {
            return x == y;
        }
    }
    false
}
struct Catalog {
    models: Vec<Value>,
    active: Vec<Value>,
    source: Source,
}
impl Catalog {
    fn local() -> Result<Self> {
        let list = connection::installed();
        let (models, active, source) = match list {
            Ok(models) => match loaded() {
                Ok(active) => (models, active, Source::Local),
                Err(_) => (models, vec![], Source::NoStatus),
            },
            Err(e) => {
                let models = cached_list().map_err(|_| tr!(offline, clean(&e.to_string())))?;
                if !io::stdout().is_terminal() {
                    eprintln!("{}", tr!(offline, clean(&e.to_string())))
                }
                (models, vec![], Source::Cache)
            }
        };
        Ok(Self::new(models, active, source))
    }
    fn new(mut models: Vec<Value>, active: Vec<Value>, source: Source) -> Self {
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
        Self {
            models,
            active,
            source,
        }
    }
    fn unknown(&self, m: &Value) -> bool {
        self.source.unknown() || m["stateUnknown"] == true
    }
    fn instances(&self, m: &Value) -> Vec<Value> {
        self.active.iter().filter(|x| same(m, x)).cloned().collect()
    }
}

fn choose(t: &mut Screen, items: &[Value], title: &str) -> Result<Value> {
    if items.is_empty() {
        return Err(tr!(no_active).into());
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
                i18n::status(m)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let n = ui::input(t, title, &list)?
        .parse::<usize>()
        .map_err(|_| tr!(invalid_number))?;
    Ok(items
        .get(n.wrapping_sub(1))
        .ok_or(tr!(number_range))?
        .clone())
}
fn execute(cmd: &mut Command) -> Result<()> {
    let (ok, msg) = estimate::capture(cmd)?;
    if !ok {
        return Err(tr!(failure, msg = msg).into());
    }
    Ok(())
}
fn safe_arg(s: &str) -> Result<&str> {
    if s.is_empty() || s.starts_with('-') || clean(s) != s {
        return Err(tr!(invalid).into());
    }
    Ok(s)
}

fn idle(m: &Value) -> Result<()> {
    if m["status"] != "idle" || m["queued"].as_u64() != Some(0) {
        return Err(tr!(blocked, clean(field(m, "identifier")), activity::state(m)).into());
    }
    Ok(())
}

fn default_context(m: &Value, max: u64) -> u64 {
    let rel = Path::new(field(m, "path"));
    if !rel.as_os_str().is_empty()
        && rel
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        let Ok(dir) = home() else {
            return max.min(4096);
        };
        let p = dir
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
    max.min(4096)
}
fn load_cmd(m: &Value, ctx: u64, parallel: u64, id: &str) -> Result<Command> {
    let mut cmd = lms()?;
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

fn load(
    t: &mut Screen,
    c: &Catalog,
    m: &Value,
    old: Option<&Value>,
    ticket: Option<guard::Ticket>,
) -> Result<()> {
    let estimate = ticket.is_none();
    ui::busy(t, tr!(checking), field(m, "modelKey"))?;
    let running = loaded()?;
    if !transaction::unchanged(&c.active, &running) {
        return Err(tr!(reselect).into());
    }
    let old = old
        .map(|x| {
            running
                .iter()
                .find(|p| p["identifier"] == x["identifier"])
                .ok_or(tr!(reselect))
        })
        .transpose()?;
    let prior = old.filter(|p| same(p, m));
    let max = m["maxContextLength"]
        .as_u64()
        .filter(|n| *n > 0)
        .unwrap_or(u32::MAX as u64)
        .min(u32::MAX as u64);
    let mut draft = None;
    let mut previous = None;
    let (ctx, parallel, ambiguous) = loop {
        let Some((ctx, parallel)) = ui::settings(t, m, prior, max, estimate, draft)? else {
            return Ok(());
        };
        ui::busy(t, tr!(estimating), field(m, "modelKey"))?;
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
    let plan = transaction::LoadPlan {
        catalog: c,
        model: m,
        old,
        ctx,
        parallel,
        ambiguous,
    };
    plan.apply(t, ticket.ok_or(tr!(canceled))?)?;
    ui::notice(
        t,
        tr!(loaded_ok),
        &format!(
            "{}    {} {ctx}    ×{parallel}",
            field(m, "modelKey"),
            tr!(length)
        ),
    )
}

fn row(c: &Catalog, m: &Value, width: usize) -> String {
    let active = c.instances(m);
    let state = if c.unknown(m) {
        "?".into()
    } else if active.is_empty() {
        "-".into()
    } else {
        active
            .iter()
            .map(|x| {
                format!(
                    "{}x {} {}",
                    number(&x["parallel"]),
                    number(&x["contextLength"]),
                    if c.source.api() {
                        tr!(loaded, 1)
                    } else {
                        i18n::status(x)
                    }
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let gb = size(&m["sizeBytes"]);
    let name = clean(field(m, "modelKey"));
    let quant = clean(field(&m["quantization"], "name"));
    let tail = format!("  {quant:>6} {gb:>9}  {state}");
    let n = width.saturating_sub(ui::cells(&tail) + 4).max(10);
    let padding = n.saturating_sub(ui::cells(&name));
    format!("{name}{}{tail}", " ".repeat(padding))
}

fn action(
    connection: &Connection,
    t: &mut Screen,
    b: u8,
    c: &Catalog,
    selected: Option<&Value>,
    #[cfg(unix)] history: &mut removal::History,
) -> Result<()> {
    if b == b'n' {
        return ui::discover::browse(t, connection, c);
    }
    if let Connection::Api(client) = connection {
        return client.action(t, b, c, selected);
    }
    if b == b'D' {
        return ui::notice(t, tr!(disk_space), &storage::report(selected));
    }
    if b == b'w' {
        ui::busy(t, tr!(activity), tr!(checking_now))?;
        return ui::notice(t, tr!(activity), &activity::report()?);
    }
    if c.source != Source::Local {
        return Err(c.source.note().into());
    }
    if b == b'i' {
        return ui::install(t);
    }
    #[cfg(unix)]
    if b == b'z' {
        return history.undo(t);
    }
    let m = selected.ok_or(tr!(no_models))?;

    let instances = c.instances(m);
    // Include the instance picker in the review. A competing writer could
    // otherwise complete a reload while this terminal waits for a number.
    let ticket = matches!(b, b's' | b'p' | 10 | 13)
        .then(|| guard::Scope::Local.prepare())
        .transpose()?;
    match b {
        b'U' => hub::update(t, m),
        b'e' if instances.len() > 1 => {
            let x = choose(t, &instances, tr!(compare_number))?;
            load(t, c, m, Some(&x), None)
        }
        b'e' => load(t, c, m, instances.first(), None),
        b's' if !instances.is_empty() => Err(tr!(already_loaded).into()),
        b's' if !c.active.is_empty() => {
            let x = choose(t, &c.active, tr!(unload_number))?;
            load(t, c, m, Some(&x), ticket)
        }
        b's' | 10 | 13 if instances.is_empty() => load(t, c, m, None, ticket),
        b'p' | 10 | 13 => {
            let x = choose(t, &instances, tr!(edit_number))?;
            load(t, c, m, Some(&x), ticket)
        }
        b'u' | b'F' => {
            let ticket = guard::Scope::Local.prepare()?;
            let picked = choose(t, &instances, tr!(unload_number))?;
            let x = transaction::current(&picked)?;
            let id = clean(safe_arg(field(&x, "identifier"))?);
            let force = b == b'F';
            let yes = if force {
                let msg = tr!(
                    force_confirm,
                    x["parallel"],
                    x["contextLength"],
                    activity::state(&x),
                    id = id
                );
                ui::input(t, tr!(force), &msg)? == "force"
            } else {
                idle(&x)?;
                ui::confirm(t, &tr!(unload_confirm, id = id))?
            };
            if yes {
                ui::busy(t, tr!(unloading), &id)?;
                transaction::unload(ticket, &x, force)?;
                ui::notice(t, tr!(unloaded), &id)?
            }
            Ok(())
        }
        #[cfg(not(unix))]
        b'd' => Err(tr!(unavailable).into()),
        #[cfg(unix)]
        b'd' => history.remove(t, m),
        _ => Ok(()),
    }
}

fn run() -> Result<()> {
    let mut args = i18n::parse(env::args().skip(1))?.into_iter().peekable();
    let (mut url, mut local, mut command) = (None, false, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--ssh" if !local && url.is_none() && command.is_none() => {
                return remote::run(&args.collect::<Vec<_>>())
            }
            "--api" if !local && url.is_none() => {
                let value = args
                    .next_if(|s| !s.starts_with('-'))
                    .or(Connection::configured_url()?)
                    .unwrap_or_else(|| api::LOOPBACK.into());
                url = Some(value);
            }
            s if s.starts_with("--api=") && !local && url.is_none() => {
                url = Some(s[6..].to_owned())
            }
            "--local" if !local && url.is_none() => local = true,
            "--version" | "-V" | "--help" | "-h" | "--disk" | "--doctor" | "--who" | "--list"
            | "-l"
                if command.is_none() =>
            {
                command = Some(arg)
            }
            _ => return Err(i18n::help().into()),
        }
    }
    match command.as_deref() {
        Some("-h" | "--help") => {
            if let Some(url) = url.as_deref() {
                let api = api::Client::new(url, None)?;
                let source = Source::Api(
                    api.kind().unwrap_or(api::Kind::Native),
                    api.address().into(),
                );
                println!("{}", i18n::guide(&source));
            } else {
                println!("{}", i18n::help());
            }
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("lmsdeck {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        None if !io::stdin().is_terminal() || !io::stdout().is_terminal() => {
            return Err(i18n::help().into())
        }
        _ => (),
    }
    let connection =
        Connection::select(url.as_deref(), local, command.as_deref() == Some("--disk"))?;
    match command.as_deref() {
        Some("--disk") => {
            if !matches!(connection, Connection::Local) {
                return Err(tr!(host_only).into());
            }
            println!("{}", storage::report(None))
        }
        Some("--doctor") => return connection.doctor(),
        Some("--who") => println!("{}", connection.report()?),
        Some("--list" | "-l") => {
            let c = connection.catalog()?;
            println!(
                "{}  {} / {} / {} / {} × {} / {}",
                c.source.label(),
                tr!(model),
                tr!(quant),
                tr!(disk),
                tr!(parallel_short),
                tr!(length),
                tr!(status)
            );
            if c.source != Source::Local {
                println!("{}", c.source.note())
            }
            for m in &c.models {
                println!("{}", row(&c, m, 100))
            }
        }
        _ => return ui::dashboard(&connection),
    }
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("lmsdeck: {e}");
        std::process::exit(1)
    }
}
