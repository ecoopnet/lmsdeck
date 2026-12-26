// Each localized format string is also checked by rustc at the call site.
use std::{collections::BTreeMap, env, fs, path::PathBuf};
include!("src/languages.rs");

fn fields(s: &str) -> Vec<&str> {
    let mut result: Vec<_> = s
        .split('{')
        .skip(1)
        .map(|x| x.split_once('}').expect("unclosed placeholder").0)
        .collect();
    result.sort_unstable();
    result
}

fn main() {
    println!("cargo:rerun-if-changed=locales");
    println!("cargo:rerun-if-changed=src/languages.rs");
    let sets: Vec<BTreeMap<String, String>> = LANGUAGES
        .iter()
        .map(|(code, _)| {
            let path = format!("locales/{code}.json");
            serde_json::from_str(&fs::read_to_string(&path).unwrap())
                .unwrap_or_else(|e| panic!("{path}: {e}"))
        })
        .collect();
    for ((code, _), entries) in LANGUAGES.iter().zip(&sets) {
        for (key, en) in &sets[0] {
            let s = entries
                .get(key)
                .unwrap_or_else(|| panic!("{code}: missing {key}"));
            assert!(!s.trim().is_empty(), "{code}: empty {key}");
            assert_eq!(
                fields(s),
                fields(en),
                "{code}: placeholders differ for {key}"
            );
            assert!(
                !s.chars().any(|c| c.is_control() && c != '\n'),
                "{code}: control character in {key}"
            );
        }
        assert_eq!(entries.len(), sets[0].len(), "{code}: unexpected keys");
    }
    let mut code = String::from("macro_rules! tr {\n");
    for (key, en) in &sets[0] {
        let choices: Vec<_> = sets.iter().map(|m| m[key].as_str()).collect();
        if !en.contains('{') {
            code += &format!(
                "({key}) => {{ [{choices}][crate::i18n::index()] }};\n",
                choices = choices
                    .iter()
                    .map(|s| format!("{s:?}"))
                    .collect::<Vec<_>>()
                    .join(",")
            );
        } else {
            code += &format!("({key}, $($a:tt)*) => {{ match crate::i18n::index() {{");
            for (i, s) in choices.iter().enumerate() {
                code += &format!("{i}=>format!({s:?},$($a)*),");
            }
            code += "_=>unreachable!(),} };\n";
        }
    }
    code += "}\n";
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("messages.rs"),
        code,
    )
    .unwrap();
}
