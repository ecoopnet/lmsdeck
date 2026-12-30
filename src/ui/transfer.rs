//! Keep transfer progress inside the alternate screen, independent of terminal width.
use super::*;
use ratatui::widgets::Gauge;
use std::process::{Child, ExitStatus, Stdio};

#[cfg(unix)]
mod pty;
#[cfg(unix)]
mod stream;
#[cfg(unix)]
pub(super) use pty::select;

#[derive(Default, Debug, PartialEq)]
struct Progress {
    percent: f64,
    amount: String,
    speed: String,
    eta: String,
}

// Preserve the distinguishing quantization / shard at the end of long filenames.
fn filename(name: &str, width: usize) -> String {
    if cells(name) <= width || width < 12 {
        return fit(name, width);
    }
    let mut start = name.len();
    let mut tail = 0;
    for (i, c) in name.char_indices().rev() {
        let size = cells(&c.to_string());
        if tail + size > width * 2 / 5 {
            break;
        }
        tail += size;
        start = i;
    }
    format!("{}{}", fit(&name[..start], width - tail), &name[start..])
}

impl Progress {
    fn draw(&self, f: &mut Frame, name: &str) {
        let a = f.area();
        let pct = format!("{:.2}%", self.percent);
        let time = if self.eta.is_empty() {
            String::new()
        } else {
            format!("{}  {}", tr!(remaining), self.eta)
        };
        let metrics = [self.amount.as_str(), self.speed.as_str(), time.as_str()];
        // Keep the most important numbers visible even below the dashboard minimum.
        if a.width < 32 || a.height < 10 {
            let lines = std::iter::once(pct.as_str())
                .chain(metrics)
                .filter(|s| !s.is_empty())
                .map(|s| Line::from(fit(s, a.width as usize)))
                .collect::<Vec<_>>();
            f.render_widget(Paragraph::new(lines).fg(MINT).bg(BG), a);
            return;
        }
        let width = a.width.min(76);
        let w = usize::from(width - 6);
        let model = name.strip_prefix("https://huggingface.co/").unwrap_or(name);
        let compact = cells(&self.amount) + cells(&self.speed) + cells(&time) + 6 > w;
        let split = cells(&self.speed) + cells(&time) + 2 > w;
        let owner = model.rsplit_once('/').filter(|_| cells(model) > w);
        let base = 8 + compact as u16 + split as u16;
        let area = center(a, width, base + owner.is_some() as u16);
        let bar_row = 3 + area.height - base;
        let title = fit(tr!(api_downloading), width as usize - 6);
        f.render_widget(panel(&title, MINT), area);
        let row = |y| Rect::new(area.x + 3, area.y + y, w as u16, 1);
        if let Some((publisher, slug)) = owner {
            f.render_widget(Line::from(fit(&format!("{publisher}/"), w)).fg(DIM), row(1));
            f.render_widget(Line::from(filename(slug, w)).bold().fg(TEXT), row(2));
        } else {
            f.render_widget(Line::from(filename(model, w)).bold().fg(TEXT), row(1));
        }
        let mut gauge = row(bar_row);
        gauge.width -= pct.len() as u16 + 2;
        f.render_widget(
            Gauge::default()
                .ratio((self.percent / 100.).clamp(0., 1.))
                .gauge_style(Style::default().fg(MINT).bg(EDGE))
                .use_unicode(true)
                .label(""),
            gauge,
        );
        f.render_widget(
            Line::from(pct).fg(MINT).bold().right_aligned(),
            row(bar_row),
        );
        let metric = |s: &str, color| Line::from(fit(s, w)).fg(color);
        f.render_widget(metric(&self.amount, TEXT), row(bar_row + 1));
        let speed_row = bar_row + 1 + compact as u16;
        if compact {
            f.render_widget(metric(&self.speed, BLUE), row(speed_row));
        } else {
            let mut speed = row(speed_row);
            speed.width -= (cells(&time) + 3) as u16;
            f.render_widget(metric(&self.speed, BLUE).right_aligned(), speed);
        }
        f.render_widget(
            metric(&time, DIM).right_aligned(),
            row(speed_row + split as u16),
        );
        let footer = shortcut("Ctrl+C", tr!(trash_cancel), false);
        #[cfg(unix)]
        let footer = {
            let mut footer = footer;
            let pause = shortcut("Ctrl+Z", tr!(suspend), false);
            if footer.width() + pause.width() + 3 <= w {
                join_keys(&mut footer, pause, 3);
            }
            footer
        };
        f.render_widget(footer, row(area.height - 2));
    }
}

// A failed read, resize or redraw must not leave an unobserved child writing
// to a partial file after the model lock is released.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn finish(status: ExitStatus, canceled: bool) -> Result<()> {
    if status.success() {
        return Ok(());
    }
    // Ctrl+C is reported as 128 + SIGINT or Windows STATUS_CONTROL_C_EXIT.
    let ctrl_c = status.code() == Some(130)
        || (cfg!(windows) && status.code() == Some(0xC000_013A_u32 as i32));
    if canceled || ctrl_c {
        return Err(tr!(download_cancel).into());
    }
    Err(format!("{}  ({status})", tr!(download_failed)).into())
}

#[cfg(not(unix))]
pub(super) fn select(t: &mut Screen, cmd: Command, _name: &str) -> Result<()> {
    native(t, cmd)
}

// Windows and Unix hosts without an available PTY still get the interactive
// picker. Do not retry via this path once a download command has started.
fn native(t: &mut Screen, mut cmd: Command) -> Result<()> {
    let status = with_shell(t, || {
        execute!(io::stdout(), terminal::DisableLineWrap)?;
        let status = cmd.status();
        execute!(io::stdout(), terminal::EnableLineWrap)?;
        status
    })?;
    finish(status, false)
}

fn bytes(n: f64) -> String {
    for (size, unit) in [(1e12, "TB"), (1e9, "GB"), (1e6, "MB"), (1e3, "kB")] {
        if n >= size {
            return format!("{:.2} {unit}", n / size);
        }
    }
    format!("{n:.0} B")
}

// For verified Hub revisions, curl already writes into a private staging file.
// Count its bytes directly instead of scraping curl's terminal progress meter.
pub(crate) fn file(
    t: &mut Screen,
    mut cmd: Command,
    path: &Path,
    name: &str,
    total: u64,
) -> Result<()> {
    let start = Instant::now();
    let mut child = Running(cmd.stdin(Stdio::null()).stderr(Stdio::null()).spawn()?);
    drop(cmd);
    loop {
        if let Some(status) = child.0.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(tr!(download_failed).into())
            };
        }
        let done = path.metadata()?.len();
        let speed = done as f64 / start.elapsed().as_secs_f64().max(0.1);
        let mut p = Progress {
            percent: 100. * done as f64 / total.max(1) as f64,
            amount: format!("{} / {}", bytes(done as f64), bytes(total as f64)),
            ..Progress::default()
        };
        if speed > 0. {
            p.speed = format!("{}/s", bytes(speed));
            let s = (total.saturating_sub(done) as f64 / speed).ceil() as u64;
            p.eta = if s >= 3600 {
                format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
            } else {
                format!("{:02}:{:02}", s / 60, s % 60)
            };
        }
        t.draw(|f| p.draw(f, name))?;
        if event::poll(Duration::from_millis(160))? && event_key(t)? == K::Char('\x03') {
            return Err(tr!(download_cancel).into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn transfer_metrics_survive_resizes_in_every_language() {
        let p = Progress {
            percent: 14.24,
            amount: "2.47 GB / 17.35 GB".into(),
            speed: "64.02 MB/s".into(),
            eta: "03:52".into(),
        };
        let all = env::var("LMSDECK_TEST_ALL_SIZES").as_deref() == Ok("1");
        let mut sizes = vec![
            (80, 24),
            (98, 24),
            (32, 10),
            (41, 10),
            (52, 16),
            (76, 12),
            (160, 24),
            (32, 24),
        ];
        if all {
            for width in 32..=160 {
                sizes.extend([10, 14, 15, 19, 20, 24].map(|h| (width, h)));
            }
        }
        for &(code, _) in i18n::LANGUAGES {
            i18n::select(code).unwrap();
            for &(w, h) in &sizes {
                let mut t = ratatui::Terminal::new(TestBackend::new(w, h)).unwrap();
                let name="https://huggingface.co/example/日本語の長いモデル名-Example-Preview-30B-Instruct-GGUF";
                let frame = t.draw(|f| p.draw(f, name)).unwrap();
                let rows: Vec<String> = frame
                    .buffer
                    .content
                    .chunks(w as usize)
                    .map(|r| r.iter().map(|c| c.symbol()).collect())
                    .collect();
                let screen = rows.join("\n");
                let single = |s: &str| s.split_whitespace().collect::<String>();
                for part in [
                    tr!(api_downloading),
                    "example/",
                    "GGUF",
                    "14.24%",
                    &p.amount,
                    &p.speed,
                    tr!(remaining),
                    &p.eta,
                    "Ctrl+C",
                    tr!(trash_cancel),
                ] {
                    assert!(
                        single(&screen).contains(&single(part)),
                        "{code} {w}x{h}: {part}\n{screen}"
                    );
                }
                assert_eq!(screen.matches('%').count(), 1);
                assert!(
                    rows.iter().any(|r| r.contains("14.24%") && r.contains('█')),
                    "{code} {w}x{h}\n{screen}"
                );
            }
        }
        i18n::select("en").unwrap();
    }
}
