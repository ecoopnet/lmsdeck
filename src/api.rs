//! LM Studio's native HTTP API. No lms, home directory or local model files.
use super::*;
use serde_json::json;
use std::{cell::Cell, collections::HashSet, net::IpAddr, time::Duration};
use ureq::http::Uri;

pub const LOOPBACK: &str = "http://127.0.0.1:1234";
const MAX_RESPONSE: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Native,
    Legacy,
    OpenAI,
}
impl Kind {
    fn path(self) -> &'static str {
        match self {
            Self::Native => "/api/v1",
            Self::Legacy => "/api/v0",
            Self::OpenAI => "/v1",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "API v1",
            Self::Legacy => "API v0",
            Self::OpenAI => "OpenAI /v1",
        }
    }
}
const KINDS: [Kind; 3] = [Kind::Native, Kind::Legacy, Kind::OpenAI];

struct Endpoint {
    root: String,
    kind: Option<Kind>,
    permits_token: bool,
    scope: guard::Scope,
}
impl Endpoint {
    fn parse(input: &str) -> Result<Self> {
        let invalid = tr!(bad_url);
        if input.is_empty()
            || input.len() > 2048
            || input.contains(['?', '#', '@', '\\'])
            || input.bytes().any(|b| !b.is_ascii_graphic())
        {
            return Err(invalid.into());
        }
        let uri = input.parse::<Uri>().map_err(|_| invalid)?;
        let scheme = uri
            .scheme_str()
            .filter(|s| matches!(*s, "http" | "https"))
            .ok_or(invalid)?;
        let authority = uri.authority().ok_or(invalid)?;
        let host = authority.host();
        let ip = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .ok();
        if host.is_empty()
            || (ip.is_none()
                && !host.split('.').all(|s| {
                    !s.is_empty()
                        && !s.starts_with('-')
                        && !s.ends_with('-')
                        && s.bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
                }))
        {
            return Err(invalid.into());
        }
        if authority.as_str() != host && authority.port_u16().is_none_or(|port| port == 0) {
            return Err(invalid.into());
        }
        let path = uri.path().trim_end_matches('/');
        if path.contains("//")
            || path.split('/').any(|s| {
                matches!(s, "." | "..")
                    || !s
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-._~".contains(&c))
            })
        {
            return Err(invalid.into());
        }
        let path = path
            .strip_suffix("/models")
            .filter(|s| KINDS.iter().any(|k| s.ends_with(k.path())))
            .unwrap_or(path);
        let kind = KINDS.into_iter().find(|k| path.ends_with(k.path()));
        let base = kind
            .and_then(|k| path.strip_suffix(k.path()))
            .unwrap_or(path);
        Ok(Self {
            root: format!("{scheme}://{authority}{base}"),
            kind,
            scope: guard::Scope::api(host),
            permits_token: scheme == "https"
                || ip.is_some_and(|n| n.is_loopback())
                || host.eq_ignore_ascii_case("localhost"),
        })
    }
}

// Never derive Debug for a type containing credentials. Do not log server bodies or
// raw networking errors, which may echo request headers or proxy configuration.
pub struct Client {
    endpoint: Endpoint,
    mode: Cell<Option<Kind>>,
    auth: Option<String>,
    agent: ureq::Agent,
}
impl Client {
    pub fn new(url: &str, token: Option<String>) -> Result<Self> {
        let endpoint = Endpoint::parse(url)?;
        let auth = match token.filter(|s| !s.is_empty()) {
            None => None,
            Some(_) if !endpoint.permits_token => return Err(tr!(insecure_token).into()),
            Some(t) if t.len() <= 8192 && t.bytes().all(|b| b.is_ascii_graphic()) => {
                Some(format!("Bearer {t}"))
            }
            Some(_) => return Err(tr!(api_auth).into()),
        };
        let mut builder = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None)
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(15)));
        if endpoint.root.starts_with("https://") {
            if let Some(path) = env::var_os("LMSDECK_CA_CERT") {
                use ureq::tls::{parse_pem, PemItem, TlsConfig};
                let pem = fs::read(path).map_err(|_| tr!(ca_error))?;
                let mut roots = Vec::new();
                for cert in parse_pem(&pem) {
                    match cert {
                        Ok(PemItem::Certificate(c)) => roots.push(c),
                        _ => return Err(tr!(ca_error).into()),
                    }
                }
                if roots.is_empty() {
                    return Err(tr!(ca_error).into());
                }
                builder = builder.tls_config(TlsConfig::builder().root_certs(roots.into()).build());
            }
        }
        let agent = builder.build().into();
        Ok(Self {
            mode: Cell::new(endpoint.kind),
            endpoint,
            auth,
            agent,
        })
    }
    pub fn matches_base(&self, url: &str) -> Result<bool> {
        Ok(self.endpoint.root == Endpoint::parse(url)?.root)
    }
    pub fn address(&self) -> &str {
        &self.endpoint.root
    }
    pub fn kind(&self) -> Option<Kind> {
        self.mode.get()
    }
    fn request(
        &self,
        kind: Kind,
        suffix: &str,
        body: Option<Value>,
        probe: bool,
    ) -> Result<Option<Value>> {
        let uri = format!("{}{}/models{suffix}", self.address(), kind.path());
        let post = body.is_some();
        let response = if let Some(value) = body {
            let mut req = self
                .agent
                .post(&uri)
                .config()
                .timeout_global(Some(Duration::from_secs(300)))
                .build()
                .header("Content-Type", "application/json");
            if let Some(v) = &self.auth {
                req = req.header("Authorization", v.as_str())
            }
            req.send(value.to_string().as_bytes())
        } else {
            let mut req = self.agent.get(&uri).header("Accept", "application/json");
            if let Some(v) = &self.auth {
                req = req.header("Authorization", v.as_str())
            }
            req.call()
        };
        let failure = if post {
            tr!(api_uncertain)
        } else {
            tr!(api_connect)
        };
        let mut response = response.map_err(|_| failure)?;
        match response.status().as_u16() {
            401 | 403 => return Err(tr!(api_auth).into()),
            404 | 405 if probe => return Ok(None),
            200..=299 => (),
            status => return Err(tr!(api_http, status).into()),
        }
        let raw = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE)
            .read_to_vec()
            .map_err(|_| failure)?;
        let invalid = if post {
            tr!(api_uncertain)
        } else {
            tr!(api_schema)
        };
        let value: Value = serde_json::from_slice(&raw).map_err(|_| invalid)?;
        // Some LM Studio versions respond with 200 + error for unknown routes.
        if probe
            && value["error"]
                .as_str()
                .is_some_and(|s| s.starts_with("Unexpected endpoint or method"))
        {
            return Ok(None);
        }
        if !value.is_object() || !value["error"].is_null() {
            return Err(invalid.into());
        }
        Ok(Some(value))
    }
    fn native(&self, suffix: &str, body: Option<Value>) -> Result<Value> {
        if self.kind() != Some(Kind::Native) {
            return Err(tr!(api_readonly).into());
        }
        self.request(Kind::Native, suffix, body, false)?
            .ok_or_else(|| tr!(api_schema).into())
    }
    pub fn catalog(&self) -> Result<Catalog> {
        let selected = self.kind();
        for kind in KINDS {
            if selected.is_some_and(|k| k != kind) {
                continue;
            }
            if let Some(data) = self.request(kind, "", None, selected.is_none())? {
                let c = decode(kind, &data, self.address())?;
                // Never silently switch protocols after a successful read.
                self.mode.set(Some(kind));
                return Ok(c);
            }
        }
        Err(tr!(api_schema).into())
    }
}

fn identifier<'a>(data: &'a Value, key: &str) -> Result<&'a str> {
    let id = field(data, key);
    if id.trim().is_empty() || id.len() > 2048 || id != clean(id) {
        return Err(tr!(api_schema).into());
    }
    Ok(id)
}
fn decode(kind: Kind, data: &Value, address: &str) -> Result<Catalog> {
    let key = if kind == Kind::Native {
        "models"
    } else {
        "data"
    };
    let rows = data[key].as_array().ok_or(tr!(api_schema))?;
    let mut models = vec![];
    let mut active = vec![];
    let mut seen = HashSet::new();
    let mut instances = HashSet::new();
    for row in rows {
        let native = kind == Kind::Native;
        let id = identifier(row, if native { "key" } else { "id" })?;
        if !seen.insert(id) {
            return Err(tr!(api_schema).into());
        }
        let publisher = if kind == Kind::OpenAI {
            "owned_by"
        } else {
            "publisher"
        };
        let quant = if let Some(q) = row["quantization"].as_str() {
            q
        } else {
            field(&row["quantization"], "name")
        };
        let mut m = json!({
            "modelKey":id, "type":field(row,"type"), "displayName":field(row,"display_name"),
            "publisher":field(row,publisher), "sizeBytes":row["size_bytes"].as_u64(),
            "quantization":{"name":quant}, "format":field(row,if native{"format"}else{"compatibility_type"}),
            "maxContextLength":row["max_context_length"].as_u64(),
        });
        if native {
            if let Some(loaded) = row["loaded_instances"].as_array() {
                for x in loaded {
                    let instance = identifier(x, "id")?;
                    if !instances.insert(instance) {
                        return Err(tr!(api_schema).into());
                    }
                    active.push(json!({
                        "modelKey":id,"identifier":instance,
                        "contextLength":x["config"]["context_length"].as_u64(),
                        "parallel":x["config"]["parallel"].as_u64(),
                        "config":x["config"],"loadedAt":x["loaded_at"]
                    }));
                }
            } else if row["loaded_instances"].is_null() {
                m["stateUnknown"] = json!(true)
            } else {
                return Err(tr!(api_schema).into());
            }
        } else if kind == Kind::Legacy && row["state"] == "loaded" {
            active.push(json!({"modelKey":id,"identifier":id,
                "contextLength":row["loaded_context_length"].as_u64()}))
        } else if kind == Kind::OpenAI || row["state"] != "not-loaded" {
            m["stateUnknown"] = json!(true);
        }
        models.push(m)
    }
    Ok(Catalog::new(
        models,
        active,
        Source::Api(kind, address.to_string()),
    ))
}

impl Client {
    pub fn report(&self) -> Result<String> {
        let c = self.catalog()?;
        let mut out = vec![c.source.label(), tr!(instances).into()];
        for x in &c.active {
            out.push(format!(
                "{}   {} {}   ×{}",
                field(x, "identifier"),
                tr!(length),
                number(&x["contextLength"]),
                number(&x["parallel"])
            ))
        }
        if c.models.iter().any(|m| c.unknown(m)) || self.kind() == Some(Kind::OpenAI) {
            out.push(tr!(unknown_state).into());
        } else if c.active.is_empty() {
            out.push(tr!(no_load).into());
        }
        out.push(tr!(api_activity).into());
        Ok(out.join("\n"))
    }
    // Other clients do not take our file lock. Re-read after a short gap,
    // especially for JIT loads that can appear while the user confirms.
    fn before_write(&self, valid: impl Fn(&Catalog) -> bool) -> Result<Catalog> {
        let read = || -> Result<Catalog> {
            let c = self.catalog()?;
            if !valid(&c) {
                return Err(tr!(changed).into());
            }
            Ok(c)
        };
        read()?;
        std::thread::sleep(transaction::SETTLE);
        read()
    }
    fn load(&self, t: &mut Screen, c: &Catalog, m: &Value) -> Result<()> {
        let ticket = self.endpoint.scope.prepare()?;
        let id = identifier(m, "modelKey")?;
        let limit = m["maxContextLength"].as_u64().filter(|&n| n > 0);
        let mut body = json!({"model":id,"echo_load_config":true});
        let mut details = format!("{}\n{id}", self.address());
        if m["type"] != "embedding" {
            let mut prompt = format!("{details}\n{}", tr!(api_context));
            if let Some(n) = limit {
                prompt.push_str(&format!("\n{}  {n}", tr!(max_ctx)))
            }
            let input = ui::input(t, tr!(loading_title), &prompt)?;
            if !input.is_empty() {
                let n = input
                    .parse::<u32>()
                    .ok()
                    .filter(|&n| n > 0 && limit.is_none_or(|l| n as u64 <= l))
                    .ok_or(tr!(range))?;
                body["context_length"] = json!(n);
                details.push_str(&format!("\n{}  {n}", tr!(length)));
            }
        }
        if !ui::confirm(t, &format!("{details}\n{}", tr!(api_load)))? {
            return Ok(());
        }
        let mut writer = ticket.acquire()?;
        ui::busy(t, tr!(loading), id)?;
        let fresh = self.before_write(|now| {
            now.models.contains(m)
                && transaction::absent(m, &now.active)
                && transaction::unchanged(&c.active, &now.active)
        })?;
        writer.mark()?;
        let response = self.native("/load", Some(body.clone()))?;
        let instance = identifier(&response, "instance_id").map_err(|_| tr!(api_uncertain))?;
        let refreshed = self.catalog().map_err(|_| tr!(api_uncertain))?;
        if !refreshed.models.contains(m)
            || !transaction::verify_addition(
                &fresh.active,
                &refreshed.active,
                m,
                instance,
                body["context_length"].as_u64(),
                None,
            )
        {
            return Err(tr!(verify_load).into());
        }
        drop(writer);
        ui::notice(t, tr!(loaded_ok), instance)
    }
    fn force(&self, t: &mut Screen, m: &Value, items: &[Value]) -> Result<()> {
        let ticket = self.endpoint.scope.prepare()?;
        let picked = choose(t, items, tr!(unload_number))?;
        let id = identifier(&picked, "identifier")?;
        let msg = tr!(
            force_confirm,
            number(&picked["parallel"]),
            number(&picked["contextLength"]),
            tr!(api_activity),
            id = id
        );
        if ui::input(t, tr!(force), &format!("{}\n{msg}", self.address()))? != "force" {
            return Ok(());
        }
        let mut writer = ticket.acquire()?;
        ui::busy(t, tr!(unloading), id)?;
        let fresh =
            self.before_write(|now| now.models.contains(m) && now.active.contains(&picked))?;
        writer.mark()?;
        let response = self.native("/unload", Some(json!({"instance_id":id})))?;
        std::thread::sleep(transaction::SETTLE);
        let after = self.catalog().map_err(|_| tr!(api_uncertain))?;
        if response["instance_id"] != id
            || !after.models.contains(m)
            || !transaction::released(&fresh.active, &after.active, &picked)
        {
            return Err(tr!(unload_failed).into());
        }
        drop(writer);
        ui::notice(t, tr!(unloaded), id)
    }
    fn download(&self, t: &mut Screen) -> Result<()> {
        let name = ui::input(
            t,
            tr!(install),
            &format!("{}\n{}", self.address(), tr!(api_install)),
        )?;
        if name.is_empty() {
            return Ok(());
        }
        self.download_model(t, &name)
    }
    pub(super) fn download_model(&self, t: &mut Screen, name: &str) -> Result<()> {
        if self.kind() != Some(Kind::Native) {
            return Err(tr!(api_readonly).into());
        }
        let link = name.strip_prefix("https://huggingface.co/");
        if !hub::repo(link.unwrap_or(name)) {
            return Err(tr!(specify).into());
        }
        let ticket = self.endpoint.scope.prepare()?;
        let mut body = json!({"model":name});
        let mut details = format!("{}\n{name}", self.address());
        if link.is_some() {
            let quant = ui::input(t, tr!(quant), tr!(api_quant))?;
            if !quant.is_empty() {
                if !hub::part(&quant) {
                    return Err(tr!(invalid).into());
                }
                body["quantization"] = json!(quant);
                details.push_str(&format!("\n{}  {quant}", tr!(quant)));
            }
        }
        if !ui::confirm(t, &format!("{details}\n{}", tr!(api_download)))? {
            return Ok(());
        }
        ui::busy(t, tr!(install), name)?;
        // Only the submission mutates state. A server-side job can continue
        // after the user leaves the progress screen.
        let mut result = {
            let mut writer = ticket.acquire()?;
            writer.mark()?;
            self.native("/download", Some(body))?
        };
        let job = field(&result, "job_id").to_owned();
        loop {
            if !job.is_empty() && result["job_id"] != job {
                return Err(tr!(api_uncertain).into());
            }
            let state = match field(&result, "status") {
                "completed" | "already_downloaded" => {
                    return ui::notice(t, tr!(download_done), name)
                }
                "failed" => return Err(tr!(download_failed).into()),
                "downloading" => tr!(api_downloading),
                "paused" => tr!(api_paused),
                _ => return Err(tr!(api_uncertain).into()),
            };
            if !hub::part(&job) {
                return Err(tr!(api_uncertain).into());
            }
            let progress = format!(
                "{} / {}",
                size(&result["downloaded_bytes"]),
                size(&result["total_size_bytes"])
            );
            let info = format!(
                "{details}\n{job}\n{state}  {progress}\n{}",
                tr!(api_progress)
            );
            if !ui::refresh_job(t, &info)? {
                return Ok(());
            }
            result = self.native(&format!("/download/status/{job}"), None)?;
        }
    }
    pub fn action(
        &self,
        t: &mut Screen,
        b: u8,
        c: &Catalog,
        selected: Option<&Value>,
    ) -> Result<()> {
        if b == b'w' {
            return ui::notice(t, tr!(instances), &self.report()?);
        }
        if self.kind() != Some(Kind::Native) {
            return Err(tr!(api_readonly).into());
        }
        if b == b'i' {
            return self.download(t);
        }
        if !matches!(b, 10 | 13 | b'u' | b'F') {
            return Err(tr!(host_only).into());
        }
        let m = selected.ok_or(tr!(no_models))?;
        if c.unknown(m) {
            return Err(tr!(unknown_state).into());
        }
        let items = c.instances(m);
        match b {
            10 | 13 if items.is_empty() => self.load(t, c, m),
            10 | 13 => Err(tr!(api_loaded).into()),
            b'F' => self.force(t, m, &items),
            _ => Err(tr!(api_busy).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoints() {
        for bad in [
            "file:///tmp/socket",
            "user:1234",
            "http://a:0",
            "http://a:65536",
            "http://a:bad",
            "http://x%40h",
            "http://user:pass@x",
            "https://x?token=a",
            "https://x/#fragment",
            "http://x/../v1",
            "http://x/\\evil",
            "https://x/a%0a",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "{bad}");
        }
        for (address, kind, root) in [
            ("http://127.0.0.1:1234/", None, LOOPBACK),
            (
                "http://[::1]:1234/api/v1/models",
                Some(Kind::Native),
                "http://[::1]:1234",
            ),
            (
                "https://server/prefix/v1",
                Some(Kind::OpenAI),
                "https://server/prefix",
            ),
            (
                "https://my-box/api/v0/",
                Some(Kind::Legacy),
                "https://my-box",
            ),
        ] {
            let ep = Endpoint::parse(address).unwrap();
            assert_eq!((ep.kind, ep.root.as_str()), (kind, root));
            assert!(ep.permits_token)
        }
        assert!(Client::new("http://localhost.example", Some("a".into())).is_err());
        assert!(Client::new("https://example.org", Some("a\r\nfoo".into())).is_err());
    }
    #[test]
    fn malformed_and_ambiguous() {
        for data in [
            json!({}),
            json!({"models":[{}]}),
            json!({"models":[{"key":"a"},{"key":"a"}]}),
            json!({"models":[{"key":"a","loaded_instances":[{"id":"one"},{"id":"one"}]}]}),
            json!({"models":[{"key":"a\u{1b}","loaded_instances":[]}]}),
            json!({"models":[{"key":"a","loaded_instances":true}]}),
        ] {
            assert!(decode(Kind::Native, &data, LOOPBACK).is_err())
        }
        let c = decode(Kind::Native, &json!({"models":[{"key":"a"}]}), LOOPBACK).unwrap();
        assert!(c.unknown(&c.models[0]))
    }
}
