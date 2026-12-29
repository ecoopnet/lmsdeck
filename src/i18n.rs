use super::*;
use std::cell::Cell;
include!("languages.rs");
thread_local! {static LANGUAGE:Cell<usize>=const{Cell::new(0)};}
pub fn index() -> usize {
    LANGUAGE.get()
}
pub fn code() -> &'static str {
    LANGUAGES[index()].0
}
fn resolve(s: &str) -> Option<usize> {
    let normalized = s
        .trim()
        .split(['.', '@'])
        .next()?
        .to_ascii_lowercase()
        .replace('_', "-");
    let base = normalized.split('-').next()?;
    let tag = match base {
        "zh" if normalized
            .split('-')
            .any(|s| matches!(s, "hant" | "tw" | "hk" | "mo")) =>
        {
            "zh-TW"
        }
        "zh" => "zh-CN",
        "pt" => "pt-BR",
        _ => base,
    };
    LANGUAGES.iter().position(|(k, _)| *k == tag)
}
pub(crate) fn select(s: &str) -> Result<()> {
    let i = if s == "auto" {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|key| env::var(key).ok())
            .find(|v| !v.trim().is_empty())
            .and_then(|v| resolve(&v))
            .unwrap_or(0)
    } else {
        resolve(s).ok_or_else(|| format!("{}: {}\n{}", tr!(lang_error), clean(s), codes()))?
    };
    LANGUAGE.set(i);
    Ok(())
}
pub fn parse(args: impl Iterator<Item = String>) -> Result<Vec<String>> {
    let mut args = args.peekable();
    let mut choice = env::var("LMSDECK_LANG")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "auto".into());
    let mut rest = vec![];
    while let Some(arg) = args.next() {
        if arg == "--lang" {
            choice = args.next().ok_or_else(codes)?
        } else if let Some(v) = arg.strip_prefix("--lang=") {
            choice = v.into()
        } else {
            rest.push(arg)
        }
    }
    select(&choice)?;
    Ok(rest)
}
fn codes() -> String {
    format!(
        "--lang {} / auto",
        LANGUAGES
            .iter()
            .map(|x| x.0)
            .collect::<Vec<_>>()
            .join(" / ")
    )
}
pub fn picker(t: &mut Screen) -> Result<()> {
    let mut list = LANGUAGES
        .iter()
        .enumerate()
        .map(|(i, (tag, label))| {
            format!(
                "{} {:>2}  {tag:<6} {label}",
                if index() == i { "●" } else { " " },
                i + 1
            )
        })
        .collect::<Vec<_>>();
    list.push(tr!(lang_pick).into());
    let choice = ui::input(t, tr!(language), &list.join("\n"))?;
    if choice.is_empty() {
        return Ok(());
    }
    if let Ok(n) = choice.parse::<usize>() {
        if !(1..=LANGUAGES.len()).contains(&n) {
            return Err(tr!(number_range).into());
        }
        LANGUAGE.set(n - 1);
        return Ok(());
    }
    select(&choice)
}
pub fn bindings(source: &Source) -> Vec<(&'static str, &'static str)> {
    let mut bindings = vec![
        ("↑↓ / j k", tr!(select)),
        ("g / G", tr!(jump)),
        ("/", tr!(find)),
        (
            "Enter",
            if source.api() {
                tr!(loading_title)
            } else {
                tr!(load)
            },
        ),
        ("s", tr!(switch_model)),
        ("p", tr!(settings)),
        ("e", tr!(estimate)),
        ("u", tr!(unload)),
        ("F", tr!(force)),
        (
            "w",
            if source.api() {
                tr!(instances)
            } else {
                tr!(activity)
            },
        ),
        ("i", tr!(install)),
        ("n", tr!(new_models)),
        ("U", tr!(updates)),
        ("d", tr!(trash)),
        ("D", tr!(disk_space)),
        ("r", tr!(refresh)),
        ("L", tr!(language)),
        ("?", tr!(help)),
        ("Ctrl+Z", tr!(suspend)),
        ("q", tr!(quit)),
    ];
    bindings.retain(|(k, _)| match *k {
        "Ctrl+Z" => cfg!(unix),
        "d" => cfg!(unix) && *source == Source::Local,
        "w" => !matches!(source, Source::Api(api::Kind::OpenAI, _)),
        "Enter" | "F" | "i" => matches!(source, Source::Local | Source::Api(api::Kind::Native, _)),
        "s" | "p" | "e" | "u" | "n" | "U" => *source == Source::Local,
        "D" => !source.api(),
        _ => true,
    });
    bindings
}
pub fn help() -> String {
    guide(&Source::Local)
}
pub fn guide(source: &Source) -> String {
    let mut lines =
        vec!["lmsdeck [--lang CODE] [--local | --api [URL] | --ssh [user@]host]".into()];
    if source.api() {
        lines.push(format!(
            "--list  {}   --who  {}",
            tr!(model_count),
            tr!(instances)
        ));
        lines.push(source.label());
        lines.push(source.note().into())
    } else {
        lines.push(format!(
            "--list  {}   --who  {}   --disk  {}",
            tr!(model_count),
            tr!(activity),
            tr!(disk_space)
        ));
        lines.push("LMSDECK_LMS / LMSDECK_MODELS_DIR".into());
    }
    lines.extend([
        format!("--api {}    LMSDECK_API / LMSDECK_API_TOKEN", api::LOOPBACK),
        format!("--doctor  {}", tr!(doctor)),
        "--help / -h    --version / -V".into(),
        codes(),
        "--lang  >  LMSDECK_LANG  >  LC_ALL  >  LC_MESSAGES  >  LANG  >  en".into(),
        tr!(language_help).into(),
        String::new(),
    ]);
    lines.extend(
        bindings(source)
            .into_iter()
            .map(|(k, v)| format!("{k:<10} {v}")),
    );
    lines.push(format!(
        "● {}   ○ {}   ? {}",
        tr!(loaded, 1),
        tr!(not_loaded),
        tr!(unknown_state)
    ));
    if !source.api() {
        lines.push(source.note().into())
    }
    lines.join("\n")
}
pub fn status(m: &Value) -> String {
    match field(m, "status") {
        "idle" => tr!(idle).into(),
        "generating" => tr!(generating).into(),
        "processingPrompt" => tr!(processing).into(),
        "loading" => tr!(loading).into(),
        "" => tr!(unknown).into(),
        s => clean(s),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tags() {
        for (tag, expected) in [
            ("en_US.UTF-8", "en"),
            ("zh-Hant-HK", "zh-TW"),
            ("zh_CN", "zh-CN"),
            ("pt", "pt-BR"),
            ("ja_JP", "ja"),
        ] {
            select(tag).unwrap();
            assert_eq!(code(), expected);
        }
        assert!(select("xx").is_err());
        select("en").unwrap();
    }
}
