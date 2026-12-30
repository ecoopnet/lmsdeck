use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Local,
    Cache,
    NoStatus,
    Api(api::Kind, String),
}
impl Source {
    pub fn api(&self) -> bool {
        matches!(self, Self::Api(..))
    }
    pub fn can_install(&self) -> bool {
        matches!(self, Self::Local | Self::Api(api::Kind::Native, _))
    }
    pub fn unknown(&self) -> bool {
        matches!(
            self,
            Self::Cache | Self::NoStatus | Self::Api(api::Kind::OpenAI, _)
        )
    }
    pub fn label(&self) -> String {
        match self {
            Self::Local => tr!(live).into(),
            Self::Cache => tr!(cache).into(),
            Self::NoStatus => tr!(unknown_state).into(),
            Self::Api(kind, host) => format!("{}  {host}", kind.label()),
        }
    }
    pub fn note(&self) -> &'static str {
        match self {
            Self::Local if cfg!(target_os = "macos") => tr!(wired_help),
            Self::Local => tr!(machine_help),
            Self::Cache => tr!(cached),
            Self::NoStatus => tr!(no_status),
            Self::Api(api::Kind::Native, _) => tr!(api_activity),
            Self::Api(..) => tr!(api_readonly),
        }
    }
}

pub enum Connection {
    Local,
    Api(Box<api::Client>),
}
impl Connection {
    pub fn configured_url() -> Result<Option<String>> {
        match env::var("LMSDECK_API") {
            Ok(v) if !v.is_empty() => Ok(Some(v)),
            Ok(_) | Err(env::VarError::NotPresent) => Ok(None),
            _ => Err(tr!(bad_url).into()),
        }
    }
    pub fn select(url: Option<&str>, local: bool, disk: bool) -> Result<Self> {
        if local {
            return Ok(Self::Local);
        }
        let configured = Self::configured_url()?;
        if let Some(url) = url.or(configured.as_deref()) {
            let token = match env::var("LMSDECK_API_TOKEN") {
                Ok(value) => Some(value),
                Err(env::VarError::NotPresent) => None,
                Err(_) => return Err(tr!(api_auth).into()),
            };
            let has_token = token.as_deref().is_some_and(|t| !t.is_empty());
            let client = api::Client::new(url, token)?;
            // A token configured for one host or path must not follow a URL override.
            if let Some(base) = configured.filter(|_| has_token) {
                if !client.matches_base(&base)? {
                    return Err(tr!(token_target).into());
                }
            }
            return Ok(Self::Api(Box::new(client)));
        }
        if disk || lms_path().is_some() || env::var_os("LMSDECK_LMS").is_some() {
            return Ok(Self::Local);
        }
        // An unconfigured probe never carries credentials. Prefer a usable
        // offline index if there is no CLI and no running loopback service.
        let api = api::Client::new(api::LOOPBACK, None)?;
        match api.catalog() {
            Ok(_) => Ok(Self::Api(Box::new(api))),
            Err(_) if cached_list().is_ok() => Ok(Self::Local),
            Err(e) => Err(format!("{}\n{e}", tr!(setup)).into()),
        }
    }
    pub fn catalog(&self) -> Result<Catalog> {
        match self {
            Self::Local => Catalog::local(),
            Self::Api(a) => a.catalog(),
        }
    }
    pub fn report(&self) -> Result<String> {
        match self {
            Self::Local => activity::report(),
            Self::Api(a) => a.report(),
        }
    }
    pub fn doctor(&self) -> Result<()> {
        println!(
            "lmsdeck {} · {} / {}",
            env!("CARGO_PKG_VERSION"),
            env::consts::OS,
            env::consts::ARCH
        );
        if matches!(self, Self::Local) {
            let path = lms_path()
                .map(|p| clean(&p.to_string_lossy()))
                .unwrap_or_else(|| tr!(unavailable).into());
            println!("lms  {path}");
        }
        let c = self.catalog()?;
        println!(
            "{}\n{}  {}",
            c.source.label(),
            tr!(model_count),
            c.models.len()
        );
        if !c.source.unknown() && !c.models.iter().any(|m| c.unknown(m)) {
            println!("{}", tr!(loaded, c.active.len()))
        }
        if c.source != Source::Local {
            println!("{}", c.source.note())
        }
        Ok(())
    }
}

pub fn home() -> Result<PathBuf> {
    env::home_dir()
        .filter(|p| p.is_absolute())
        .map(|p| p.join(".lmstudio"))
        .ok_or_else(|| tr!(need_home).into())
}
fn executable(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

pub fn lms_path() -> Option<PathBuf> {
    if let Some(path) = env::var_os("LMSDECK_LMS") {
        return Some(PathBuf::from(path)).filter(|p| executable(p));
    }
    let name = if cfg!(windows) { "lms.exe" } else { "lms" };
    let bundled = home().ok().map(|p| p.join("bin").join(name));
    bundled.filter(|p| executable(p)).or_else(|| {
        env::split_paths(&env::var_os("PATH")?)
            .map(|d| d.join(name))
            .find(|p| executable(p))
    })
}
pub fn lms() -> Result<Command> {
    let mut cmd = Command::new(lms_path().ok_or(tr!(setup))?);
    cmd.env_remove("LMSDECK_API_TOKEN");
    Ok(cmd)
}
pub fn query(args: &[&str]) -> Result<Vec<Value>> {
    let out = lms()?
        .args(args)
        .arg("--json")
        .env("NO_COLOR", "1")
        .output()?;
    if !out.status.success() {
        let reason = clean(&String::from_utf8_lossy(&out.stderr));
        return Err(if reason.trim().is_empty() {
            format!("lms {} ({})", args.join(" "), out.status)
        } else {
            reason
        }
        .into());
    }
    let rows: Vec<Value> = serde_json::from_slice(&out.stdout)?;
    if rows
        .iter()
        .any(|m| !m.is_object() || field(m, "modelKey").is_empty())
    {
        return Err(tr!(api_schema).into());
    }
    Ok(rows
        .into_iter()
        .filter(|m| {
            m["deviceIdentifier"].is_null() && matches!(field(m, "type"), "" | "llm" | "vlm")
        })
        .collect())
}
pub fn installed() -> Result<Vec<Value>> {
    query(&["ls", "--llm"]).or_else(|_| query(&["ls"]))
}

pub fn loaded() -> Result<Vec<Value>> {
    let rows = query(&["ps"])?;
    let mut seen = std::collections::HashSet::new();
    if rows.iter().any(|x| {
        let id = field(x, "identifier");
        field(x, "modelKey").is_empty()
            || id.trim().is_empty()
            || id != clean(id)
            || !seen.insert(id)
    }) {
        return Err(tr!(no_status).into());
    }
    Ok(rows)
}
