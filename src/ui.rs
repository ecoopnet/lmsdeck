use super::*;
use crossterm::{
    event::{self, Event, KeyCode as K, KeyEventKind, KeyModifiers},
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    prelude::*,
    widgets::{Block, BorderType, Clear, LineGauge, Paragraph, Wrap},
};
use std::time::{Duration, Instant};

const BG: Color = Color::Rgb(15, 21, 33);
const PANEL: Color = Color::Rgb(22, 31, 46);
const EDGE: Color = Color::Rgb(65, 85, 111);
const TEXT: Color = Color::Rgb(225, 233, 246);
const DIM: Color = Color::Rgb(150, 170, 198);
const MINT: Color = Color::Rgb(90, 227, 193);
const BLUE: Color = Color::Rgb(132, 191, 255);
const GOLD: Color = Color::Rgb(255, 197, 111);
const PICK: Color = Color::Rgb(31, 71, 89);
pub type Screen = ratatui::Terminal<CrosstermBackend<io::Stdout>>;
struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, crossterm::cursor::Show);
    }
}
fn screen<T>(run: impl FnOnce(&mut Screen) -> Result<T>) -> Result<T> {
    terminal::enable_raw_mode()?;
    let _guard = Reset;
    execute!(io::stdout(), EnterAlternateScreen)?;
    let mut t = ratatui::Terminal::new(CrosstermBackend::new(io::stdout()))?;
    t.clear()?;
    run(&mut t)
}
pub fn with_shell<T>(t: &mut Screen, action: impl FnOnce() -> io::Result<T>) -> Result<T> {
    terminal::disable_raw_mode()?;
    execute!(io::stdout(), LeaveAlternateScreen, crossterm::cursor::Show)?;
    let result = action();
    terminal::enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen)?;
    t.clear()?;
    Ok(result?)
}

fn suspend() -> io::Result<()> {
    // Only signal this process. A background resume must not reclaim the terminal.
    // SAFETY: these POSIX calls take only integer signal numbers and file descriptors.
    unsafe {
        if libc::raise(libc::SIGTSTP) != 0 {
            return Err(io::Error::last_os_error());
        }
        loop {
            let foreground = libc::tcgetpgrp(libc::STDIN_FILENO);
            if foreground < 0 {
                return Err(io::Error::last_os_error());
            }
            if foreground == libc::getpgrp() {
                return Ok(());
            }
            if libc::raise(libc::SIGSTOP) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
}

fn event_key(t: &mut Screen) -> Result<K> {
    match event::read()? {
        Event::Key(k) if k.kind != KeyEventKind::Release => {
            if k.modifiers.contains(KeyModifiers::CONTROL) {
                return Ok(match k.code {
                    K::Char('c' | 'd') => K::Char('\x03'),
                    K::Char('z') => {
                        with_shell(t, suspend)?;
                        K::Null
                    }
                    _ => K::Null,
                });
            }
            Ok(k.code)
        }
        _ => Ok(K::Null),
    }
}
fn panel(title: &str, accent: Color) -> Block<'_> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(EDGE)
        .style(Style::new().fg(TEXT).bg(PANEL))
        .title(format!(" {title} ").fg(accent).bold())
}
fn center(a: Rect, w: u16, h: u16) -> Rect {
    let (w, h) = (w.min(a.width), h.min(a.height));
    Rect::new(a.x + (a.width - w) / 2, a.y + (a.height - h) / 2, w, h)
}
fn line(f: &mut Frame, r: Rect, i: u16, t: impl Into<Line<'static>>) {
    if i < r.height {
        f.render_widget(t.into(), Rect::new(r.x, r.y + i, r.width, 1))
    }
}
fn text(v: &Value, k: &str) -> String {
    let s = clean(field(v, k));
    if s.is_empty() {
        "—".into()
    } else {
        s
    }
}
fn disk(v: &Value) -> String {
    format!(
        "{:.1} GB",
        v["sizeBytes"].as_f64().unwrap_or_default() / 1e9
    )
}
pub fn read(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}
#[derive(Default)]
struct Stats {
    wired: Option<f64>,
    ram: Option<f64>,
    storage: Option<storage::Disk>,
}
impl Stats {
    fn get() -> Self {
        if let Some((total, available)) = estimate::linux_ram() {
            return Self {
                ram: Some(total / 1e9),
                wired: Some((total - available) / 1e9),
                storage: storage::disk(&storage::root(None)),
            };
        }
        let vm = read("/usr/bin/vm_stat", &[]);
        let page = vm
            .lines()
            .next()
            .and_then(|s| s.split_whitespace().find_map(|x| x.parse::<f64>().ok()));
        let wired = vm
            .lines()
            .find_map(|l| l.strip_prefix("Pages wired down:"))
            .and_then(|n| n.trim().trim_end_matches('.').parse::<f64>().ok())
            .zip(page)
            .map(|(n, p)| n * p / 1e9);
        let ram = read("/usr/sbin/sysctl", &["-n", "hw.memsize"])
            .trim()
            .parse::<f64>()
            .ok()
            .map(|n| n / 1e9);
        let storage = storage::disk(&storage::root(None));
        Self {
            wired,
            ram,
            storage,
        }
    }
    fn render(&self, f: &mut Frame, a: Rect) {
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(50), Constraint::Fill(1)]).areas(a);
        let gauge = |f: &mut Frame, a: Rect, name: String, ratio: f64, color: Color| {
            f.render_widget(
                LineGauge::default()
                    .label(name.fg(TEXT))
                    .filled_style(color)
                    .unfilled_style(EDGE)
                    .ratio(ratio.clamp(0., 1.)),
                a,
            );
        };
        if let Some(n) = self.wired {
            if let Some(total) = self.ram {
                gauge(
                    f,
                    left,
                    format!(
                        " {} {n:.0}/{total:.0}G",
                        if cfg!(target_os = "linux") {
                            "RAM"
                        } else {
                            "Wired"
                        }
                    ),
                    n / total,
                    MINT,
                )
            } else {
                line(f, left, 0, format!(" Wired  {n:.1} GB").fg(MINT))
            }
        } else {
            line(f, left, 0, " Wired  —".fg(DIM))
        }
        if let Some(d) = self.storage {
            let (used, total, free) = (
                (d.total - d.free) as f64 / 1e9,
                d.total as f64 / 1e9,
                d.free as f64 / 1e9,
            );
            let label = if right.width >= 38 {
                format!(" Disk {used:.0}/{total:.0} GB  空き {free:.0} GB")
            } else {
                format!(" D {used:.0}/{total:.0}G")
            };
            gauge(
                f,
                right,
                label,
                used / total,
                if free / total < 0.1 { GOLD } else { BLUE },
            )
        } else {
            line(f, right, 0, " Disk —".fg(DIM))
        }
    }
}
#[derive(Default)]
struct View {
    pos: usize,
    query: String,
    search: bool,
    help: bool,
    stats: Stats,
}
impl View {
    fn items<'a>(&self, c: &'a Catalog) -> Vec<&'a Value> {
        let q = self.query.to_lowercase();
        c.models
            .iter()
            .filter(|m| {
                ["modelKey", "displayName", "publisher"]
                    .iter()
                    .any(|k| field(m, k).to_lowercase().contains(&q))
            })
            .collect()
    }
    fn draw(&self, f: &mut Frame, c: &Catalog, items: &[&Value]) {
        let a = f.area();
        f.render_widget(Block::new().bg(BG).fg(TEXT), a);
        if a.width < 32 || a.height < 10 {
            f.render_widget(
                Paragraph::new("lmsdeck   32×10 以上に拡大\nq 終了").fg(GOLD),
                a,
            );
            return;
        }
        let wide = a.width >= 102;
        let tall = a.height >= 20;
        let [head, meter, body, foot] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(if tall { 2 } else { 0 }),
            Constraint::Fill(1),
            Constraint::Length(if a.height >= 15 { 3 } else { 2 }),
        ])
        .areas(a);
        let status = if c.offline {
            " CACHE ".bg(GOLD).fg(BG)
        } else {
            format!(" LIVE · {} loaded ", c.active.len())
                .bg(MINT)
                .fg(BG)
        };
        let mut h = vec![
            " lmsdeck ".bg(BLUE).fg(BG).bold(),
            "  ".into(),
            status.bold(),
            format!("  {} models", c.models.len()).fg(TEXT),
        ];
        if let Ok(host) = env::var("LMSDECK_REMOTE") {
            h.insert(
                1,
                format!(
                    " SSH {} ",
                    clean(&host).chars().take(30).collect::<String>()
                )
                .fg(GOLD)
                .bold(),
            );
        } else if a.width >= 58 {
            h.push(if c.offline {
                "   読取専用 · r で再接続".fg(GOLD)
            } else {
                "   LM Studio  /  Local".fg(DIM)
            })
        }
        line(f, head, 0, Line::from(h));
        if tall {
            self.stats
                .render(f, Rect::new(meter.x, meter.y + 1, meter.width - 1, 1))
        }
        let [list, detail] = if wide {
            Layout::horizontal([
                Constraint::Fill(1),
                Constraint::Length((a.width / 3).min(52)),
            ])
            .areas(body)
        } else {
            Layout::vertical([
                Constraint::Fill(1),
                Constraint::Length(if tall {
                    6
                } else if a.height >= 15 {
                    4
                } else {
                    0
                }),
            ])
            .areas(body)
        };
        let title = if self.search || !self.query.is_empty() {
            format!(
                "検索 / {}{}",
                self.query,
                if self.search { "▏" } else { "" }
            )
        } else {
            format!(
                "モデル  {}/{}",
                if items.is_empty() { 0 } else { self.pos + 1 },
                items.len()
            )
        };
        let b = panel(&title, MINT);
        let r = b.inner(list);
        f.render_widget(b, list);
        let n = r.height.saturating_sub(1) as usize;
        let start = self
            .pos
            .saturating_sub(n / 2)
            .min(items.len().saturating_sub(n));
        let quant = r.width >= 57;
        let storage = r.width >= 44;
        let state = r.width >= 69;
        let cols = Layout::horizontal([
            Constraint::Length(4),
            Constraint::Fill(1),
            Constraint::Length(if quant { 10 } else { 0 }),
            Constraint::Length(if storage { 10 } else { 0 }),
            Constraint::Length(if state { 12 } else { 0 }),
        ])
        .split(r);
        for (j, s) in ["", "MODEL", "QUANT", "DISK", "PARALLEL"]
            .iter()
            .enumerate()
        {
            line(f, cols[j], 0, (*s).fg(DIM))
        }
        if items.is_empty() {
            line(f, r, 1, "  該当なし  /  Esc で解除".fg(GOLD))
        }
        for (i, m) in items.iter().enumerate().skip(start).take(n) {
            let y = (1 + i - start) as u16;
            let active = c.instances(m);
            let on = !active.is_empty();
            let selected = i == self.pos;
            if selected {
                f.render_widget(Block::new().bg(PICK), Rect::new(r.x, r.y + y, r.width, 1))
            }
            let mark = if on {
                "●"
            } else if c.offline {
                "?"
            } else {
                "○"
            };
            line(
                f,
                cols[0],
                y,
                format!("{} {mark}", if selected { "▌" } else { " " }).fg(if on || selected {
                    MINT
                } else {
                    DIM
                }),
            );
            let key = text(m, "modelKey");
            let w = cols[1].width.saturating_sub(1) as usize;
            let name = if key.is_ascii() && key.len() > w && w > 10 {
                format!("{}…{}", &key[..w - 8], &key[key.len() - 7..])
            } else {
                key
            };
            line(
                f,
                cols[1],
                y,
                name.fg(if selected { MINT } else { TEXT }).bold(),
            );
            line(f, cols[2], y, text(&m["quantization"], "name").fg(BLUE));
            line(f, cols[3], y, disk(m).fg(DIM));
            if let Some(x) = active.first() {
                line(
                    f,
                    cols[4],
                    y,
                    format!("×{} {}", x["parallel"], text(x, "status")).fg(MINT),
                )
            }
        }
        if let Some(m) = items.get(self.pos) {
            details(f, detail, c, m, wide)
        }
        let tips = if a.width >= 62 {
            vec![
                " ↑↓ 選択   / 検索   Enter 追加・設定   s 切替   p 並列",
                " e 見積   u 解放   i 追加   n 新着   U 更新確認   d ゴミ箱",
                " D ディスク   r 再読込  w 接続元  F 強制解放  ? ヘルプ   q 終了",
            ]
        } else {
            vec![
                " ↑↓ 選択  / 検索  s 切替",
                " Enter 設定  ? 操作  q 終了",
                " n 新着  U 更新  D 容量",
            ]
        };
        for (i, t) in tips.into_iter().enumerate() {
            line(f, foot, i as u16, t.fg(if i == 0 { MINT } else { DIM }))
        }
        if self.search {
            f.render_widget(
                Paragraph::new(" Enter 確定   Esc 解除").fg(MINT).bg(BG),
                foot,
            )
        }
        if self.help {
            let area = center(a, 70, 18);
            f.render_widget(Clear, area);
            f.render_widget(Paragraph::new(format!("\n{HELP}\n\n● ロード中   ○ 未ロード   ? 状態不明\nWired は Mac 全体の固定メモリ。DISK はモデル容量。D で全体容量。\nEsc で戻る")).wrap(Wrap{trim:false}).block(panel("操作ガイド",MINT)),area)
        }
    }
}
fn details(f: &mut Frame, a: Rect, c: &Catalog, m: &Value, wide: bool) {
    if a.height < 2 {
        return;
    }
    let xs = c.instances(m);
    let state = if c.offline {
        "状態不明".into()
    } else if xs.is_empty() {
        "未ロード".into()
    } else {
        format!("ロード中 ×{}", xs.len())
    };
    let title = format!("詳細  ·  {state}");
    let mut lines = vec![Line::from(text(m, "modelKey").bold().fg(MINT))];
    let max = m["maxContextLength"]
        .as_u64()
        .map(|v| v.to_string())
        .unwrap_or_else(|| "—".into());
    let format = text(m, "format");
    let q = text(&m["quantization"], "name");
    if wide {
        lines.push(Line::from(text(m, "displayName").fg(DIM)));
        lines.push(Line::default());
        for (k, v) in [
            ("形式", format),
            ("量子化", q),
            ("ディスク", disk(m)),
            ("最大長", max),
        ] {
            lines.push(Line::from(vec![format!("{k}  ").fg(DIM), v.fg(BLUE)]))
        }
        lines.push(Line::default());
    } else {
        lines.push(Line::from(format!("{q}  {}  max {max}", disk(m)).fg(BLUE)))
    }
    for x in xs {
        lines.push(Line::from(
            format!(
                "×{}  {} ctx  {}",
                x["parallel"],
                x["contextLength"],
                activity::state(&x)
            )
            .fg(MINT),
        ));
        lines.push(Line::from(
            format!("ID  {}", text(&x, "identifier")).fg(DIM),
        ));
    }
    if wide {
        lines.push(Line::default());
        lines.push(Line::from(text(m, "path").fg(DIM)))
    }
    f.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(panel(&title, BLUE)),
        a,
    )
}

pub fn dashboard() -> Result<()> {
    screen(|t| {
        busy(t, "LM Studio", "モデルを取得中")?;
        let mut c = Catalog::read()?;
        let mut v = View::default();
        loop {
            v.stats = Stats::get();
            let mut last = Instant::now();
            let (b, selected) = loop {
                let items = v.items(&c);
                v.pos = v.pos.min(items.len().saturating_sub(1));
                t.draw(|f| v.draw(f, &c, &items))?;
                if !event::poll(Duration::from_secs(3))? {
                    v.stats = Stats::get();
                    last = Instant::now();
                    continue;
                }
                let key = event_key(t)?;
                if key == K::Char('\x03') {
                    return Ok(());
                }
                if v.help {
                    if matches!(key, K::Esc | K::Char('?' | 'q') | K::Enter) {
                        v.help = false
                    }
                    continue;
                }
                if v.search {
                    match key {
                        K::Char(ch) if !ch.is_control() => v.query.push(ch),
                        K::Backspace => {
                            v.query.pop();
                        }
                        K::Enter => v.search = false,
                        K::Esc => {
                            v.query.clear();
                            v.search = false
                        }
                        _ => (),
                    }
                    v.pos = 0;
                    continue;
                }
                match key {
                    K::Char('j') | K::Down => v.pos += 1,
                    K::Char('k') | K::Up => v.pos = v.pos.saturating_sub(1),
                    K::Home | K::Char('g') => v.pos = 0,
                    K::End | K::Char('G') => v.pos = items.len().saturating_sub(1),
                    K::Char('/') => {
                        v.search = true;
                        v.query.clear();
                        v.pos = 0
                    }
                    K::Esc => {
                        v.query.clear();
                        v.pos = 0
                    }
                    K::Char('?') => v.help = true,
                    K::Char(
                        'F' | 'w' | 'q' | 'r' | 'D' | 'U' | 'n' | 'i' | 'd' | 's' | 'u' | 'p' | 'e',
                    )
                    | K::Enter => {
                        let b = if let K::Char(ch) = key { ch as u8 } else { 13 };
                        break (b, items.get(v.pos).copied().cloned());
                    }
                    _ => (),
                }
                if last.elapsed() > Duration::from_secs(5) {
                    v.stats = Stats::get();
                    last = Instant::now()
                }
            };
            if b == b'q' {
                return Ok(());
            }
            if b != b'r' {
                if let Err(e) = action(t, b, &c, selected.as_ref()) {
                    if e.to_string() != "キャンセル" {
                        notice(t, "操作を中止しました", &e.to_string())?
                    }
                }
            }
            busy(t, "LM Studio", "更新中")?;
            c = Catalog::read()?;
            if let Some(m) = selected {
                v.pos = v.items(&c).iter().position(|x| same(x, &m)).unwrap_or(0)
            }
        }
    })
}

pub fn settings(
    t: &mut Screen,
    m: &Value,
    prior: Option<&Value>,
    max: u64,
    estimate: bool,
    draft: Option<(u64, u64)>,
) -> Result<Option<(u64, u64)>> {
    let mut fields = [
        prior
            .and_then(|x| x["contextLength"].as_u64())
            .unwrap_or_else(|| default_context(m, max))
            .to_string(),
        prior
            .and_then(|x| x["parallel"].as_u64())
            .unwrap_or(1)
            .to_string(),
    ];
    if let Some((n, p)) = draft {
        fields = [n.to_string(), p.to_string()]
    }
    let mut pos = 0usize;
    let mut replace = true;
    let mut error = "";
    loop {
        t.draw(|f| {
            let a = f.area();
            f.render_widget(Block::new().bg(BG), a);
            let area = center(a, 62, 12);
            let b = panel(
                if estimate {
                    "メモリ見積もり"
                } else {
                    "ロード設定"
                },
                MINT,
            );
            let r = b.inner(area);
            f.render_widget(b, area);
            line(f, r, 0, format!(" {}", text(m, "modelKey")).fg(TEXT).bold());
            let current = prior
                .map(|p| format!("現在 {} ×{}  /  ", p["contextLength"], p["parallel"]))
                .unwrap_or_default();
            line(f, r, 1, format!(" {current}最大 {max} tokens").fg(DIM));
            for (i, name) in ["コンテキスト長", "並列数"].iter().enumerate() {
                let hot = pos == i;
                let value = format!(
                    " {}  {name}   {} {} ",
                    if hot { "›" } else { " " },
                    fields[i],
                    if hot { "▏" } else { "" }
                );
                line(
                    f,
                    r,
                    3 + 2 * i as u16,
                    if hot {
                        value.fg(MINT).bg(PICK).bold()
                    } else {
                        value.fg(TEXT)
                    },
                );
            }
            line(f, r, 6, error.fg(GOLD));
            line(f, r, 7, " 数字で入力   ← → 調整   Tab 項目移動".fg(DIM));
            line(
                f,
                r,
                8,
                if pos == 0 {
                    " Enter 次へ   Esc 戻る".fg(BLUE)
                } else {
                    " Enter 見積もりへ   Esc 戻る".fg(BLUE)
                },
            );
        })?;
        let key = event_key(t)?;
        let cap = [max, u32::MAX.into()][pos];
        match key {
            K::Esc | K::Char('q' | '\x03') => return Ok(None),
            K::Char(ch) if ch.is_ascii_digit() => {
                if replace {
                    fields[pos].clear()
                }
                replace = false;
                if fields[pos].len() < 10 {
                    fields[pos].push(ch)
                }
            }
            K::Backspace => {
                fields[pos].pop();
                replace = false
            }
            K::Left | K::Right => {
                let n = fields[pos].parse::<u64>().unwrap_or(1);
                let n = match (pos, key) {
                    (0, K::Left) => n / 2,
                    (0, _) => n * 2,
                    (_, K::Left) => n.saturating_sub(1),
                    _ => n + 1,
                };
                fields[pos] = n.clamp(1, cap).to_string();
                replace = true
            }
            K::Tab | K::BackTab | K::Up | K::Down => {
                pos = 1 - pos;
                replace = true
            }
            K::Enter => {
                let n = fields[0].parse::<u64>().unwrap_or(0);
                let p = fields[1].parse::<u32>().unwrap_or(0);
                if n == 0 || n > max {
                    pos = 0;
                    error = " 長さが範囲外です"
                } else if pos == 0 {
                    pos = 1;
                    error = ""
                } else if p == 0 {
                    error = " 並列数は1以上です"
                } else {
                    return Ok(Some((n, p.into())));
                }
                replace = true;
            }
            _ => (),
        }
    }
}

pub fn busy(t: &mut Screen, title: &str, msg: &str) -> Result<()> {
    t.draw(|f| {
        let a = center(f.area(), 72, 5);
        f.render_widget(
            Paragraph::new(format!("\n  {}", clean(msg)))
                .fg(TEXT)
                .block(panel(title, MINT)),
            a,
        )
    })?;
    Ok(())
}

fn page(
    t: &mut Screen,
    title: &str,
    rows: &[(String, Color)],
    footer: &str,
    offset: &mut usize,
) -> Result<bool> {
    let mut bottom = false;
    t.draw(|f| {
        let a = center(f.area(), 88, rows.len() as u16 + 7);
        let b = panel(title, MINT);
        let r = b.inner(a);
        f.render_widget(b, a);
        let mut lines = Vec::new();
        for (s, color) in rows {
            let mut part = String::new();
            for ch in s.chars() {
                if Line::from(format!("{part}{ch}")).width() > r.width.saturating_sub(2) as usize {
                    lines.push(Line::from(format!(" {part}")).fg(*color));
                    part.clear()
                }
                part.push(ch)
            }
            lines.push(Line::from(format!(" {part}")).fg(*color));
        }
        let h = r.height.saturating_sub(2) as usize;
        let limit = lines.len().saturating_sub(h);
        *offset = (*offset).min(limit);
        bottom = *offset == limit;
        for (i, l) in lines.into_iter().skip(*offset).take(h).enumerate() {
            line(f, r, i as u16, l)
        }
        if limit > 0 {
            line(
                f,
                r,
                h as u16,
                format!(" ↑↓ スクロール  {}/{}", *offset + 1, limit + 1).fg(DIM),
            )
        }
        line(f, r, h as u16 + 1, format!(" {footer}").fg(MINT).bold())
    })?;
    Ok(bottom)
}
fn nav(t: &mut Screen, offset: &mut usize) -> Result<K> {
    match event_key(t)? {
        K::Up => *offset = offset.saturating_sub(1),
        K::Down => *offset += 1,
        K::PageDown => *offset += 8,
        K::PageUp => *offset = offset.saturating_sub(8),
        K::End => *offset = usize::MAX / 2,
        K::Home => *offset = 0,
        key => return Ok(key),
    }
    Ok(K::Null)
}
fn rows(msg: &str) -> Vec<(String, Color)> {
    msg.lines().map(|l| (clean(l), TEXT)).collect()
}
pub fn notice(t: &mut Screen, title: &str, msg: &str) -> Result<()> {
    let mut offset = 0;
    loop {
        page(t, title, &rows(msg), "Enter で一覧へ", &mut offset)?;
        if matches!(
            nav(t, &mut offset)?,
            K::Esc | K::Enter | K::Char('q' | '\x03')
        ) {
            return Ok(());
        }
    }
}
pub fn input(t: &mut Screen, title: &str, msg: &str) -> Result<String> {
    let mut offset = 0;
    let mut s = String::new();
    loop {
        let end = page(
            t,
            title,
            &rows(msg),
            &format!("› {s}▏   Enter 確定  Esc 戻る"),
            &mut offset,
        )?;
        match nav(t, &mut offset)? {
            K::Esc | K::Char('\x03') => return Err("キャンセル".into()),
            K::Char(c) if !c.is_control() => s.push(c),
            K::Backspace => {
                s.pop();
            }
            K::Enter if end => return Ok(s.trim().to_string()),
            K::Enter => offset += 5,
            _ => (),
        }
    }
}
pub fn confirm(t: &mut Screen, msg: &str) -> Result<bool> {
    let mut offset = 0;
    loop {
        let end = page(
            t,
            "実行確認",
            &rows(msg),
            "y 実行   Enter / Esc 中止",
            &mut offset,
        )?;
        match nav(t, &mut offset)? {
            K::Char('y') if end => return Ok(true),
            K::Esc | K::Enter | K::Char('n' | 'q' | '\x03') => return Ok(false),
            _ => (),
        }
    }
}
pub fn install(t: &mut Screen) -> Result<()> {
    let s = input(
        t,
        "インストール",
        "モデル名 / Hugging Face URL\n次に LM Studio で配布元と量子化版を選択",
    )?;
    if s.is_empty() {
        return Ok(());
    }
    download(t, &s)
}
pub fn download(t: &mut Screen, s: &str) -> Result<()> {
    let mut cmd = lms();
    cmd.args(["get", "--select", safe_arg(s)?]);
    if !with_shell(t, || cmd.status())?.success() {
        return Err("ダウンロードを中止しました".into());
    }
    notice(t, "ダウンロード処理終了", s)
}

pub enum Decision {
    Edit,
    Cancel,
    Apply,
}
pub struct Review<'a> {
    pub model: &'a Value,
    pub old: Option<&'a Value>,
    pub ctx: u64,
    pub parallel: u64,
    pub previous: Option<&'a estimate::Estimate>,
    pub candidate: &'a estimate::Estimate,
    pub estimate: bool,
}
impl Review<'_> {
    fn lines(&self) -> Vec<(String, Color)> {
        use estimate::{change, gib};
        let x = self.candidate;
        let mut lines = vec![(text(self.model, "modelKey"), MINT)];
        if let Some(p) = self.old {
            lines.push((
                format!(
                    "{}  {}   {}",
                    if self.estimate {
                        "比較元"
                    } else {
                        "先に解放"
                    },
                    text(p, "identifier"),
                    text(p, "status")
                ),
                GOLD,
            ));
        } else {
            lines.push(("追加ロード  ·  現在のモデルは維持".into(), DIM))
        }
        lines.push((
            "項目            現在            変更後          差分".into(),
            BLUE,
        ));
        for (label, key, n) in [
            ("長さ    ", "contextLength", self.ctx),
            ("並列数  ", "parallel", self.parallel),
        ] {
            let old = self.old.and_then(|p| p[key].as_u64());
            let before = old.map(|i| i.to_string()).unwrap_or_else(|| "—".into());
            let diff = old
                .map(|i| format!("{:+}", n as i128 - i as i128))
                .unwrap_or_else(|| "—".into());
            lines.push((format!("{label}        {before:<16}{n:<16}{diff}"), TEXT))
        }
        let prev = self.previous.and_then(|a| a.total);
        for (label, a, b) in [
            ("合計推定", prev, x.total),
            ("GPU 推定", self.previous.and_then(|a| a.gpu), x.gpu),
        ] {
            let delta = if self.old.is_none() { Some(0.) } else { a };
            lines.push((
                format!(
                    "{label}        {:<16}{:<16}{}",
                    gib(a),
                    gib(b),
                    change(delta, b)
                ),
                MINT,
            ))
        }
        let baseline = if self.old.is_none() { Some(0.) } else { prev };
        let delta = x.total.zip(baseline).map(|(b, a)| b - a);
        lines.push((
            "GPU は内数。現在のメモリは現設定からの推定値です。".into(),
            DIM,
        ));
        for (i, s) in estimate::memory(delta).into_iter().enumerate() {
            lines.push((s, if i == 0 { BLUE } else { DIM }))
        }
        if !x.success {
            lines.push(("見積もりコマンド失敗 · 実行不可".into(), GOLD))
        } else if x.report.contains("fail to load") {
            lines.push((
                "警告  LM Studio は保護設定によりロード失敗と予測".into(),
                GOLD,
            ));
            if self.old.is_some() {
                lines.push((
                    "現モデルの解放前の判定です。解放後の成功は未確定です。".into(),
                    GOLD,
                ))
            }
        } else if x.warning() {
            lines.push(("保護判定を確認できません".into(), GOLD))
        } else {
            lines.push(("LM Studio  ·  ロード可能の見込み".into(), MINT))
        }
        if self.old.is_some() && !self.estimate {
            lines.push((
                "再ロードで会話のキャッシュは失われます。失敗時は復旧を試みます。".into(),
                DIM,
            ))
        }
        lines
    }
    pub fn show(&self, t: &mut Screen) -> Result<Decision> {
        let lines = self.lines();
        let mut offset = 0;
        let allow = !self.estimate && self.candidate.success;
        let mut raw = false;
        let original = rows(&self.candidate.report);
        loop {
            let keys = if raw {
                "v 比較に戻る"
            } else if allow {
                "y 実行   e 再編集   v 原文   Esc 中止"
            } else {
                "e 再編集   v 原文   Enter 一覧へ"
            };
            let end = page(
                t,
                if raw {
                    "LM Studio  ·  原文"
                } else {
                    "メモリ見積もり  /  比較"
                },
                if raw { &original } else { &lines },
                keys,
                &mut offset,
            )?;
            let choice = nav(t, &mut offset)?;
            match choice {
                K::Char('v') => {
                    raw = !raw;
                    offset = 0
                }
                K::Esc | K::Enter if raw => {
                    raw = false;
                    offset = 0
                }
                K::Char('e') => return Ok(Decision::Edit),
                K::Char('y') if !raw && allow && end => {
                    let warning = "保護設定による拒否の可能性があります。\n既存モデルを解放する場合、復元できない可能性があります。\n保護設定を維持したまま試しますか？";
                    if !self.candidate.warning() || confirm(t, warning)? {
                        return Ok(Decision::Apply);
                    }
                }
                K::Esc | K::Enter | K::Char('q' | 'n' | '\x03') => return Ok(Decision::Cancel),
                _ => (),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use serde_json::json;
    #[test]
    fn responsive() {
        let m = json!({"modelKey":"qwen3.8-flash-next-uncensored","displayName":"Qwen3.8 Flash Next Uncensored","format":"gguf","quantization":{"name":"Q4_K_M"},"sizeBytes":119200000000u64,"maxContextLength":262144});
        let mut x = m.clone();
        x["status"] = json!("idle");
        x["identifier"] = json!("local");
        x["contextLength"] = json!(131072);
        x["parallel"] = json!(2);
        let c = Catalog {
            models: vec![m],
            active: vec![x],
            offline: false,
        };
        let mut v = View::default();
        for (w, h) in [(120, 24), (80, 24), (48, 16), (32, 10), (24, 8)] {
            let mut t = ratatui::Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| v.draw(f, &c, &v.items(&c))).unwrap();
            let buf = t.backend().buffer();
            let rows = buf
                .content
                .chunks(w as usize)
                .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n");
            assert!(rows.contains("lmsdeck"));
            if w >= 80 {
                assert!(rows.contains("131072"));
                assert!(rows.contains("119.2 GB"))
            }
            if w == 80 {
                println!("{rows}")
            }
            v.help = true;
            t.draw(|f| v.draw(f, &c, &[])).unwrap();
            v.help = false;
        }
        v.query = "QWEN".into();
        assert_eq!(v.items(&c).len(), 1);
        v.query = "missing".into();
        assert!(v.items(&c).is_empty());
    }
}
