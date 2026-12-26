use super::*;
use std::collections::BTreeMap;

pub fn state(m: &Value) -> String {
    let status = i18n::status(m);
    let count = m["queued"]
        .as_u64()
        .map(|n| n.to_string())
        .unwrap_or_else(|| "?".into());
    tr!(
        queued,
        if status.is_empty() {
            tr!(unknown)
        } else {
            &status
        },
        count = count
    )
}

pub fn report() -> Result<String> {
    let mut lines = vec![tr!(instances).to_owned()];
    for m in loaded()? {
        lines.push(format!(
            "{}  ×{}  {}",
            clean(field(&m, "identifier")),
            number(&m["parallel"]),
            state(&m)
        ));
    }
    if lines.len() == 1 {
        lines.push(tr!(no_load).into())
    }
    lines.push(String::new());
    lines.push(clients());
    Ok(lines.join("\n"))
}

fn clients() -> String {
    let Ok(mut cli) = lms() else {
        return tr!(setup).into();
    };
    let status = cli
        .args(["server", "status", "--json"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| serde_json::from_slice::<Value>(&o.stdout).ok());
    if status.as_ref().is_some_and(|s| s["running"] == false) {
        return tr!(stopped).into();
    }
    let Some(port) = status
        .and_then(|s| s["port"].as_u64())
        .and_then(|n| u16::try_from(n).ok())
        .filter(|n| *n != 0)
    else {
        return tr!(no_port).into();
    };
    let mut lines = vec![tr!(clients, port = port), tr!(attribution).to_owned()];
    let tool = if cfg!(target_os = "macos") {
        "/usr/sbin/lsof"
    } else {
        "/usr/bin/lsof"
    };
    if cfg!(windows) {
        lines.push(tr!(unavailable).into());
        return lines.join("\n");
    }
    match Command::new(if Path::new(tool).exists() {
        tool
    } else {
        "lsof"
    })
    .args([
        "-nP",
        &format!("-iTCP:{port}"),
        "-sTCP:ESTABLISHED",
        "-FpcLn",
    ])
    .output()
    {
        Ok(out)
            if out.status.success() || (out.status.code() == Some(1) && out.stderr.is_empty()) =>
        {
            let peers = connections(&String::from_utf8_lossy(&out.stdout), port);
            if peers.is_empty() {
                lines.push(tr!(no_clients).into())
            }
            lines.extend(peers);
        }
        _ => lines.push(tr!(lsof_error).into()),
    }
    lines.join("\n")
}

// Match both endpoints to avoid attributing unrelated outbound connections
// on the same port to this server. Do not inspect request bodies or argv.
fn connections(raw: &str, port: u16) -> Vec<String> {
    let suffix = format!(":{port}");
    let (mut pid, mut user, mut command) = ("", "?", "?");
    let mut outgoing = BTreeMap::new();
    let mut incoming = vec![];
    for line in raw.lines() {
        if let Some(p) = line.strip_prefix('p') {
            pid = p;
            user = "?";
            command = "?";
        }
        if let Some(s) = line.strip_prefix('L') {
            user = s;
        }
        if let Some(s) = line.strip_prefix('c') {
            command = s;
        }
        if let Some((left, right)) = line.strip_prefix('n').and_then(|s| s.split_once("->")) {
            let right = right.split_whitespace().next().unwrap_or("");
            if left.ends_with(&suffix) {
                incoming.push((right, left))
            }
            if right.ends_with(&suffix) {
                outgoing.insert(
                    (left, right),
                    format!("{command}  PID {pid}  {} {user}", tr!(username)),
                );
            }
        }
    }
    let mut grouped = BTreeMap::new();
    for pair in incoming {
        let label = outgoing
            .get(&pair)
            .cloned()
            .unwrap_or_else(|| tr!(process_unknown, pair.0));
        *grouped.entry(clean(&label)).or_insert(0usize) += 1;
    }
    grouped
        .into_iter()
        .map(|(k, v)| tr!(connections, k = k, v = v))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_and_remote() {
        let log="p1\ncserver\nLme\nn127.0.0.1:1234->127.0.0.1:42\nn[::1]:1234->[::1]:70\nn10.0.0.1:1234->10.0.0.3:88\np2\ncopencode\nLdev\nn127.0.0.1:42->127.0.0.1:1234\nn[::1]:70->[::1]:1234\np4\ncother\nn10.0.0.1:22->10.0.0.9:1234";
        assert_eq!(
            connections(log, 1234),
            [
                "10.0.0.3:88  Unknown process  (connections: 1)",
                "opencode  PID 2  User dev  (connections: 2)"
            ]
        );
    }
}
