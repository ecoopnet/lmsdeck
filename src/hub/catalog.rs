//! Public Hub queries are separate from LM Studio connections. Only the chosen
//! source, order and explicitly submitted search term leave the machine.
use super::*;
use std::{collections::HashSet, io::Read, process::Stdio, thread};

const LIMIT: usize = 100;
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope {
    pub owner: Option<&'static str>,
    pub format: &'static str,
}
pub const SCOPES: [Scope; 4] = [
    Scope {
        owner: Some("lmstudio-community"),
        format: "GGUF",
    },
    Scope {
        owner: None,
        format: "GGUF",
    },
    Scope {
        owner: Some("mlx-community"),
        format: "MLX",
    },
    Scope {
        owner: None,
        format: "MLX",
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub scope: Scope,
    pub popular: bool,
    pub term: String,
}
impl Default for Query {
    fn default() -> Self {
        Self {
            scope: SCOPES[0],
            popular: false,
            term: String::new(),
        }
    }
}

#[derive(Debug)]
pub struct Entry {
    pub id: String,
    pub created: String,
    pub downloads: Option<u64>,
    pub license: Option<String>,
    pub matched: bool,
}
impl Entry {
    pub fn names(&self) -> (&str, &str) {
        self.id.split_once('/').expect("validated Hub repository")
    }
    pub fn url(&self) -> String {
        format!("https://huggingface.co/{}", self.id)
    }
}

fn date(s: &str) -> Option<&str> {
    let day = s.get(..10)?;
    day.bytes()
        .enumerate()
        .all(|(i, b)| {
            if matches!(i, 4 | 7) {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
        .then_some(day)
}

// Do not infer installation or usage history from a short key, display name
// or publisher. The CLI may include a file path under the repository directory.
fn matches_inventory(c: &Catalog, id: &str) -> bool {
    c.models.iter().any(|m| {
        let path = field(m, "path");
        let mut parts = path.split(['/', '\\']);
        let folder = parts.next().zip(parts.next());
        ["modelKey", "indexedModelIdentifier"]
            .iter()
            .any(|key| field(m, key).eq_ignore_ascii_case(id))
            || folder
                .zip(id.split_once('/'))
                .is_some_and(|((a, b), (owner, name))| {
                    a.eq_ignore_ascii_case(owner) && b.eq_ignore_ascii_case(name)
                })
    })
}

impl Query {
    fn command(&self) -> Result<Command> {
        let sort = if self.popular {
            "downloads"
        } else {
            "createdAt"
        };
        let mut url = format!(
            "https://huggingface.co/api/models?filter={}&sort={sort}&direction=-1&limit={LIMIT}&gated=false&expand=createdAt&expand=downloads&expand=tags&expand=disabled&expand=private&expand=gated",
            self.scope.format.to_ascii_lowercase()
        );
        if let Some(owner) = self.scope.owner {
            url.push_str("&author=");
            url.push_str(owner);
        }
        let mut cmd = curl();
        cmd.args([
            "-s",
            "--max-time",
            "25",
            "--max-filesize",
            &MAX_BYTES.to_string(),
            "--globoff",
        ]);
        if !self.term.is_empty() {
            if self.term.len() > 256 || clean(&self.term) != self.term {
                return Err(tr!(invalid).into());
            }
            cmd.args([
                "--get",
                "--data-urlencode",
                &format!("search={}", self.term),
            ]);
        }
        cmd.arg(url)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped());
        Ok(cmd)
    }

    fn parse(&self, data: &Value, inventory: &Catalog) -> Result<Vec<Entry>> {
        let mut seen = HashSet::new();
        let mut entries = vec![];
        for m in data.as_array().ok_or(tr!(bad_format))?.iter().take(LIMIT) {
            let id = field(m, "id");
            if !repo(id)
                || m["private"] == true
                || m["disabled"] == true
                || !matches!(m["gated"], Value::Null | Value::Bool(false))
                || self
                    .scope
                    .owner
                    .is_some_and(|author| id.split_once('/').map(|x| x.0) != Some(author))
                || !seen.insert(id.to_ascii_lowercase())
            {
                continue;
            }
            let license = m["tags"].as_array().and_then(|tags| {
                tags.iter()
                    .find_map(|v| v.as_str()?.strip_prefix("license:").filter(|s| part(s)))
            });
            entries.push(Entry {
                id: id.to_owned(),
                created: date(field(m, "createdAt")).unwrap_or("—").into(),
                downloads: m["downloads"].as_u64(),
                license: license.map(str::to_owned),
                matched: matches_inventory(inventory, id),
            });
        }
        Ok(entries)
    }

    // At most one request at a time. On Esc (or a terminal error) reap curl
    // before returning, so an old response can never replace a newer view.
    pub fn fetch(
        &self,
        inventory: &Catalog,
        mut cancel: impl FnMut() -> Result<bool>,
    ) -> Result<Option<Vec<Entry>>> {
        let mut child = self.command()?.spawn().map_err(|_| tr!(catalog_error))?;
        let out = child.stdout.take().expect("piped curl output");
        let bytes = thread::scope(|scope| -> Result<Option<Vec<u8>>> {
            let reader = thread::Builder::new().spawn_scoped(scope, move || {
                let mut bytes = Vec::new();
                out.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
                Ok::<_, io::Error>(bytes)
            });
            let result = (|| {
                let reader = reader?;
                loop {
                    if let Some(status) = child.try_wait()? {
                        let bytes = reader.join().map_err(|_| tr!(catalog_error))??;
                        if !status.success() || bytes.len() as u64 > MAX_BYTES {
                            return Err(tr!(catalog_error).into());
                        }
                        return Ok(Some(bytes));
                    }
                    if cancel()? {
                        return Ok(None);
                    }
                }
            })();
            if !matches!(result, Ok(Some(_))) {
                let _ = child.kill();
                let _ = child.wait();
            }
            result
        })?;
        bytes
            .map(|raw| {
                let data = serde_json::from_slice(&raw).map_err(|_| tr!(bad_format))?;
                self.parse(&data, inventory)
            })
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn public_request_uses_only_explicit_filters() {
        for scope in SCOPES {
            let q = Query {
                scope,
                popular: true,
                term: "探す/a+b &author=someone#frag".into(),
            };
            let command = q.command().unwrap();
            let args = command
                .get_args()
                .map(|a| a.to_str().unwrap())
                .collect::<Vec<_>>();
            let url = args.last().unwrap();
            assert!(url.starts_with("https://huggingface.co/api/models?filter="));
            assert!(url.contains(&format!(
                "filter={}&sort=downloads",
                scope.format.to_ascii_lowercase()
            )));
            assert!(url.contains("&limit=100&gated=false"));
            assert!(args
                .windows(2)
                .any(|s| s == ["--data-urlencode", "search=探す/a+b &author=someone#frag"]));
            assert!(!url.contains("someone"));
            assert_eq!(url.split_once("&author=").map(|(_, a)| a), scope.owner);
            assert!(command
                .get_envs()
                .any(|(k, v)| k == "LMSDECK_API_TOKEN" && v.is_none()));
        }
        assert!((Query {
            term: "test\nnext".into(),
            ..Default::default()
        })
        .command()
        .is_err());
        let q = Query::default().command().unwrap();
        let url = q.get_args().last().unwrap().to_str().unwrap();
        assert!(url.contains("filter=gguf&sort=createdAt"));
        assert!(url.ends_with("&author=lmstudio-community"));
    }

    #[test]
    fn skips_unsafe_ids_and_mismatched_authors() {
        let q = Query::default();
        let c = Catalog::new(vec![], vec![], Source::Local);
        let data = json!([
            {"id":"lmstudio-community/alpha","createdAt":"2026-12-29T00:00:00Z","tags":["gguf","license:apache-2.0"],"downloads":44},
            {"id":"lmstudio-community/ALPHA"},
            {"id":"lmstudio-community/test/evil"},
            {"id":"lmstudio-community/test?abc"},
            {"id":"lmstudio-community/../test"},
            {"id":"lmstudio-community/hidden","private":true},
            {"id":"lmstudio-community/gated","gated":"auto"},
            {"id":"lmstudio-community/blocked","disabled":true},
            {"id":"lmstudio-community/\u{001b}[2J"},
            {"id":"lmstudio-community-fake/other"},
            {"id":"lmstudio-community/second","createdAt":"2026-\u{001b}[2J","tags":["license:\u{001b}[2J"],"downloads":-1}
        ]);
        let entries = q.parse(&data, &c).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].created, "2026-12-29");
        assert_eq!(entries[0].license.as_deref(), Some("apache-2.0"));
        assert_eq!(entries[0].downloads, Some(44));
        assert_eq!(entries[1].created, "—");
        assert_eq!(entries[1].license, None);
        assert_eq!(entries[1].downloads, None);
        assert!(q.parse(&json!({"error":"no access"}), &c).is_err());
    }

    #[test]
    fn matching_requires_a_complete_repository_id() {
        let c = Catalog::new(
            vec![
                json!({"modelKey":"windows","path":r"Vendor\A-GGUF\file.gguf"}),
                json!({"modelKey":"unix","path":"vendor/b-mlx/model.safetensors"}),
                json!({"modelKey":"vendor/c"}),
                json!({"modelKey":"d","publisher":"vendor"}),
                json!({"modelKey":"vendor/eee","path":"somebody/e"}),
            ],
            vec![],
            Source::Local,
        );
        for id in ["vendor/a-gguf", "vendor/B-MLX", "vendor/c", "somebody/e"] {
            assert!(matches_inventory(&c, id), "{id}");
        }
        for id in [
            "vendor/a",
            "vendor/d",
            "vendor/e",
            "vendor/b",
            "someone/b-mlx",
        ] {
            assert!(!matches_inventory(&c, id), "{id}");
        }
    }
}
