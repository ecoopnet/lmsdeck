use super::*;
const GIB: f64 = 1073741824.;
pub fn plain(s: &str) -> String {
    let mut it = s.chars().peekable();
    let mut buf = String::new();
    while let Some(c) = it.next() {
        if c == '\x1b' && it.peek() == Some(&'[') {
            it.next();
            for x in it.by_ref() {
                if ('@'..='~').contains(&x) {
                    break;
                }
            }
        } else if c == '\r' || c == '\n' {
            buf.push('\n')
        } else if !c.is_control() {
            buf.push(c)
        }
    }
    buf.trim().to_owned()
}
pub fn capture(cmd: &mut Command) -> Result<(bool, String)> {
    let out = cmd.env("NO_COLOR", "1").output()?;
    let s = plain(&format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    ));
    Ok((out.status.success(), s))
}
fn amount(s: &str, key: &str) -> Option<f64> {
    let row = s.lines().find_map(|l| l.trim().strip_prefix(key))?;
    let mut parts = row.split_whitespace();
    let n = parts.next()?.replace(',', "").parse::<f64>().ok()?;
    let scale = match parts.next()? {
        "GiB" => 1.,
        "GB" => 1e9 / GIB,
        "MiB" => 1. / 1024.,
        "MB" => 1e6 / GIB,
        "KiB" => 1024. / GIB,
        "B" => 1. / GIB,
        _ => return None,
    };
    (n.is_finite() && n >= 0.).then_some(n * scale)
}
pub struct Estimate {
    pub total: Option<f64>,
    pub gpu: Option<f64>,
    pub report: String,
    pub success: bool,
    pub ambiguous: bool,
}
impl Estimate {
    pub fn get(m: &Value, ctx: u64, p: u64) -> Result<Self> {
        let (success, report) =
            capture(load_cmd(m, ctx, p, "")?.args(["--estimate-only", "--yes"]))?;
        let ambiguous = report.contains("models match") || report.contains("Loading the first one");
        let actual = report
            .lines()
            .find_map(|l| l.trim().strip_prefix("Model:"))
            .map(str::trim);
        if (ambiguous || actual.is_some()) && actual != Some(field(m, "modelKey")) {
            return Err(tr!(mismatch).into());
        }
        if !success && report.is_empty() {
            return Err(tr!(estimate_failed).into());
        }
        let total = amount(&report, "Estimated Total Memory:");
        let gpu = amount(&report, "Estimated GPU Memory:");
        Ok(Self {
            total,
            gpu,
            report,
            success,
            ambiguous,
        })
    }
    // Restores have no interactive override for ambiguous selection or
    // resource warnings. Apply the same policy to undo and switch rollback.
    pub fn check_restore(&self) -> Result<()> {
        if self.ambiguous {
            return Err(tr!(selection).into());
        }
        if self.warning() {
            return Err(if self.report.contains("fail to load") {
                tr!(guard_warning)
            } else if !self.success {
                tr!(estimate_failed)
            } else {
                tr!(no_guard)
            }
            .into());
        }
        Ok(())
    }

    pub fn warning(&self) -> bool {
        !self.success
            || !self.report.contains("may be loaded")
            || self.report.contains("fail to load")
    }
}
pub fn gib(n: Option<f64>) -> String {
    n.map(|x| format!("{x:.2} GiB"))
        .unwrap_or_else(|| "—".into())
}
pub fn change(before: Option<f64>, after: Option<f64>) -> String {
    after
        .zip(before)
        .map(|(b, a)| format!("{:+.2} GiB", b - a))
        .unwrap_or_else(|| "—".into())
}
#[cfg(windows)]
pub fn system_ram() -> Option<(f64, f64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: pass a writable, fully initialized struct with the required size.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return None;
    }
    Some((status.ullTotalPhys as f64, status.ullAvailPhys as f64))
}
#[cfg(unix)]
pub fn system_ram() -> Option<(f64, f64)> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let bytes = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse::<f64>()
            .ok()
            .map(|n| n * 1024.)
    };
    Some((bytes("MemTotal:")?, bytes("MemAvailable:")?))
}
pub fn memory(delta: Option<f64>) -> Vec<String> {
    if let Some((total, avail)) = system_ram() {
        return vec![
            tr!(
                available,
                gib(Some(total / GIB)),
                gib(Some(avail / GIB)),
                gib(delta.map(|d| avail / GIB - d))
            ),
            tr!(vram).into(),
        ];
    }
    if !cfg!(target_os = "macos") {
        return vec![tr!(unavailable).into()];
    }
    let vm = ui::read("/usr/bin/vm_stat", &[]);
    let page = vm
        .lines()
        .next()
        .and_then(|s| s.split_whitespace().find_map(|x| x.parse::<f64>().ok()));
    let count = |label: &str| {
        vm.lines()
            .find_map(|l| l.strip_prefix(label))
            .and_then(|s| s.trim().trim_end_matches('.').parse::<f64>().ok())
            .zip(page)
            .map(|(n, p)| n * p / GIB)
    };
    let free = count("Pages free:");
    let inactive = count("Pages inactive:");
    let margin = free.zip(inactive).zip(delta).map(|((a, b), d)| a + b - d);
    let ram = ui::read("/usr/sbin/sysctl", &["-n", "hw.memsize"])
        .trim()
        .parse::<f64>()
        .ok()
        .map(|n| n / GIB);
    let swap = ui::read("/usr/sbin/sysctl", &["-n", "vm.swapusage"]);
    let used = swap
        .split_once("used =")
        .and_then(|(_, s)| s.split_whitespace().next())
        .unwrap_or("—");
    let cfg: Value = home()
        .ok()
        .and_then(|dir| fs::read(dir.join("settings.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mode = field(&cfg["modelLoadingGuardrails"], "mode");
    vec![
        tr!(
            margin,
            gib(margin),
            if mode.is_empty() { "—" } else { mode }
        ),
        tr!(free_ram, gib(free), gib(inactive), gib(ram)),
        tr!(
            swap,
            gib(count("Pages wired down:")),
            gib(count("Pages occupied by compressor:")),
            used
        ),
        tr!(reclaim).into(),
    ]
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses() {
        let s = plain(
            "\x1b[31mEstimated Total Memory: 124.66 GiB\x1b[0m\r\nEstimated GPU Memory: 2048 MiB",
        );
        assert_eq!(amount(&s, "Estimated Total Memory:"), Some(124.66));
        assert_eq!(amount(&s, "Estimated GPU Memory:"), Some(2.));
        assert_eq!(amount("unknown", "Estimated Total Memory:"), None);
        assert_eq!(change(Some(124.66), Some(120.)), "-4.66 GiB");
    }
}
