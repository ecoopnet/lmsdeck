use super::*;
pub(super) mod discover;
pub(super) mod transfer;
#[cfg(unix)]
pub(super) mod trash;
use crossterm::{
    event::{self, Event, KeyCode as K, KeyEventKind, KeyModifiers},
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    prelude::*,
    widgets::{Block, BorderType, LineGauge, Paragraph, Wrap},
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

#[cfg(unix)]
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

fn event_key(_t: &mut Screen) -> Result<K> {
    match event::read()? {
        Event::Key(k) if k.kind != KeyEventKind::Release => {
            if k.modifiers.contains(KeyModifiers::CONTROL) {
                return Ok(match k.code {
                    K::Char('c' | 'd') => K::Char('\x03'),
                    #[cfg(unix)]
                    K::Char('z') => {
                        with_shell(_t, suspend)?;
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
pub(crate) fn cells(s: &str) -> usize {
    Line::from(s).width()
}

pub(crate) fn fit(s: &str, w: usize) -> String {
    if cells(s) <= w {
        return s.into();
    }
    if w == 0 {
        return String::new();
    }
    let mut out = String::new();
    for ch in s.chars() {
        if cells(&out) + cells(&ch.to_string()) >= w {
            break;
        }
        out.push(ch)
    }
    out.push('…');
    out
}

fn pack(parts: &[String], width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for part in parts {
        let last = lines.last_mut().unwrap();
        if !last.is_empty() && cells(last) + cells(part) + 2 > width {
            lines.push(part.clone())
        } else {
            if !last.is_empty() {
                last.push_str("  ")
            }
            last.push_str(part)
        }
    }
    lines
}

// The dashboard and the Hub share the same hierarchy. Keep the primary action
// and exit/help visible, then add whole shortcuts as space permits.
fn shortcut(key: &str, label: &str, primary: bool) -> Line<'static> {
    let key = format!(" {key} ");
    Line::from(vec![
        if primary {
            key.fg(BG).bg(MINT)
        } else {
            key.fg(BLUE).bg(PANEL)
        }
        .bold(),
        format!(" {label}").fg(if primary { TEXT } else { DIM }),
    ])
}
fn join_keys(left: &mut Line<'static>, right: Line<'static>, gap: usize) {
    left.push_span(" ".repeat(gap));
    for s in right.spans {
        left.push_span(s);
    }
}
fn key_bar(
    width: usize,
    first: Line<'static>,
    more: &[(&str, &str)],
    end: Line<'static>,
) -> Vec<Line<'static>> {
    // Keep the first secondary action (e.g. search in the Hub) next to the
    // primary one, moving Help/Back to their own row on narrow terminals.
    let mut left = first;
    let mut rows = Vec::new();
    for (i, &(key, label)) in more.iter().enumerate() {
        let entry = shortcut(key, label, false);
        if left.width() + entry.width() + 2 > width {
            continue;
        }
        if i == 0 || left.width() + entry.width() + end.width() + 4 <= width {
            join_keys(&mut left, entry, 2);
        }
    }
    if left.width() + end.width() + 2 > width {
        rows.push(std::mem::take(&mut left));
    }
    let gap = width.saturating_sub(left.width() + end.width());
    join_keys(&mut left, end, gap);
    rows.push(left);
    rows
}
fn shortcuts(
    width: usize,
    c: &Catalog,
    current: Option<&Value>,
    can_undo: bool,
) -> Vec<Line<'static>> {
    let mut end = shortcut("?", tr!(help_short), false);
    join_keys(&mut end, shortcut("q", tr!(quit), false), 2);
    let mut keys = vec![];
    if can_undo && c.source == Source::Local {
        keys.push(("z", tr!(undo_short)));
    }
    if let Some(m) = current {
        let loaded = !c.instances(m).is_empty();
        match c.source {
            Source::Local if loaded => keys.push(("Enter", tr!(edit_short))),
            Source::Local | Source::Api(api::Kind::Native, _) if !loaded && !c.unknown(m) => {
                keys.push(("Enter", tr!(load_short)))
            }
            _ => (),
        }
    }
    keys.extend([("/", tr!(find)), ("r", tr!(refresh)), ("↑↓", tr!(select))]);
    key_bar(width, shortcut("n", tr!(new_models), true), &keys, end)
}
fn line(f: &mut Frame, r: Rect, i: u16, t: impl Into<Line<'static>>) {
    #[cfg(test)]
    assert!(i < r.height, "{}: row {i} beyond {:?}", i18n::code(), r);
    if i < r.height {
        let line = t.into();
        #[cfg(test)]
        assert!(
            line.width() <= r.width as usize,
            "{}: line wider than {} cells: {:?}",
            i18n::code(),
            r.width,
            line
        );
        f.render_widget(line, Rect::new(r.x, r.y + i, r.width, 1))
    }
}
fn text(v: &Value, k: &str) -> String {
    if k == "status" {
        return i18n::status(v);
    }
    let s = clean(field(v, k));
    if s.is_empty() {
        "—".into()
    } else {
        s
    }
}
fn disk(v: &Value) -> String {
    size(&v["sizeBytes"])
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
    fn get(source: &Source) -> Self {
        if source.api() {
            return Self::default();
        }
        if let Some((total, available)) = estimate::system_ram() {
            return Self {
                ram: Some(total / 1e9),
                wired: Some((total - available) / 1e9),
                storage: storage::disk(&storage::root(None)),
            };
        }
        if !cfg!(target_os = "macos") {
            return Self {
                storage: storage::disk(&storage::root(None)),
                ..Self::default()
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
                    .label(fit(&name, a.width.saturating_sub(1) as usize).fg(TEXT))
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
                        if !cfg!(target_os = "macos") {
                            "RAM"
                        } else {
                            tr!(wired)
                        }
                    ),
                    n / total,
                    MINT,
                )
            } else {
                line(f, left, 0, format!(" {}  {n:.1} GB", tr!(wired)).fg(MINT))
            }
        } else {
            line(f, left, 0, " RAM —".fg(DIM))
        }
        if let Some(d) = self.storage {
            let (used, total, free) = (
                (d.total - d.free) as f64 / 1e9,
                d.total as f64 / 1e9,
                d.free as f64 / 1e9,
            );
            let full = tr!(gauge, used = used, total = total, free = free);
            let label = if cells(&full) < right.width as usize {
                full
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
            line(f, right, 0, format!(" {} —", tr!(disk)).fg(DIM))
        }
    }
}
#[derive(Default)]
struct View {
    pos: usize,
    query: String,
    search: bool,
    stats: Stats,
    #[cfg(unix)]
    history: removal::History,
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
        if too_small(f) {
            return;
        }
        let wide = a.width >= 102;
        let tall = a.height >= 20;
        let tips = if self.search {
            wrap_cells(tr!(filter_keys), a.width as usize)
                .into_iter()
                .map(|s| Line::from(s.fg(MINT)))
                .collect()
        } else {
            #[cfg(unix)]
            let can_undo = self.history.can_undo();
            #[cfg(not(unix))]
            let can_undo = false;
            shortcuts(a.width as usize, c, items.get(self.pos).copied(), can_undo)
        };
        let [head, meter, body, foot] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(if tall { 2 } else { 0 }),
            Constraint::Fill(1),
            Constraint::Length(tips.len() as u16),
        ])
        .areas(a);
        let mut h = vec![" lmsdeck ".bg(BLUE).fg(BG).bold()];
        if let Source::Api(kind, address) = &c.source {
            let hint = format!(
                " {} {} ",
                kind.label(),
                address
                    .split_once("://")
                    .map_or(address.as_str(), |(_, v)| v)
            );
            h.push(fit(&hint, a.width as usize - 9).fg(GOLD).bold());
        } else if let Ok(host) = env::var("LMSDECK_REMOTE") {
            h.push(
                fit(
                    &format!(" SSH {} ", clean(&host)),
                    (a.width as usize / 3).max(11),
                )
                .fg(GOLD)
                .bold(),
            );
        }
        let status = if c.source.unknown() || c.models.iter().any(|m| c.unknown(m)) {
            format!(
                " {} ",
                if c.source == Source::Cache {
                    tr!(cache)
                } else {
                    tr!(unknown_state)
                }
            )
            .bg(GOLD)
        } else {
            format!(" {} · {} ", tr!(live), c.active.len()).bg(MINT)
        };
        let tag = if c.source.api() {
            String::new()
        } else if c.source.unknown() {
            tr!(reconnect).into()
        } else if env::var_os("LMSDECK_REMOTE").is_some() {
            String::new()
        } else {
            format!("LM Studio / {}", tr!(local))
        };
        for span in [
            status.fg(BG).bold(),
            format!("  {}: {}", tr!(model_count), c.models.len()).fg(TEXT),
            format!("  {tag}").fg(DIM),
        ] {
            if h.iter().map(Span::width).sum::<usize>() + span.width() <= a.width as usize {
                h.push(span)
            }
        }
        line(f, head, 0, Line::from(h));
        if tall && c.source.api() {
            line(
                f,
                meter,
                1,
                fit(c.source.note(), meter.width as usize).fg(DIM),
            )
        } else if tall {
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
                    5
                } else {
                    1
                }),
            ])
            .areas(body)
        };
        let title = if self.search || !self.query.is_empty() {
            tr!(filter, self.query, if self.search { "▏" } else { "" })
        } else {
            tr!(
                models,
                if items.is_empty() { 0 } else { self.pos + 1 },
                items.len()
            )
        };
        let title = fit(&title, list.width.saturating_sub(4) as usize);
        let b = panel(&title, MINT);
        let r = b.inner(list);
        f.render_widget(b, list);
        let n = r.height.saturating_sub(1) as usize;
        let start = self
            .pos
            .saturating_sub(n / 2)
            .min(items.len().saturating_sub(n));
        let quant_width = (cells(tr!(quant)) as u16 + 1).max(11);
        let quant = r.width >= 47 + quant_width;
        let storage = r.width >= 44;
        let state = r.width >= 57 + quant_width;
        let cols = Layout::horizontal([
            Constraint::Length(4),
            Constraint::Fill(1),
            Constraint::Length(if quant { quant_width } else { 0 }),
            Constraint::Length(if storage { 10 } else { 0 }),
            Constraint::Length(if state { 15 } else { 0 }),
        ])
        .split(r);
        for (j, s) in ["", tr!(model), tr!(quant), tr!(disk), tr!(parallel_short)]
            .iter()
            .enumerate()
        {
            if cols[j].width != 0 {
                line(
                    f,
                    cols[j],
                    0,
                    fit(s, cols[j].width.saturating_sub(1) as usize).fg(DIM),
                )
            }
        }
        if items.is_empty() {
            let label = if self.query.is_empty() {
                tr!(no_models)
            } else {
                tr!(empty_filter)
            };
            line(f, r, 1, fit(label, r.width as usize).fg(GOLD));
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
            } else if c.unknown(m) {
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
                fit(&key, w)
            };
            line(
                f,
                cols[1],
                y,
                name.fg(if selected { MINT } else { TEXT }).bold(),
            );
            if quant {
                line(
                    f,
                    cols[2],
                    y,
                    fit(
                        &text(&m["quantization"], "name"),
                        cols[2].width as usize - 1,
                    )
                    .fg(BLUE),
                )
            }
            if storage {
                line(f, cols[3], y, fit(&disk(m), 9).fg(DIM))
            }
            if let Some(x) = active.first().filter(|_| state) {
                line(
                    f,
                    cols[4],
                    y,
                    fit(
                        &format!(
                            "×{} {}",
                            number(&x["parallel"]),
                            if c.source.api() {
                                tr!(loaded, active.len())
                            } else {
                                i18n::status(x)
                            }
                        ),
                        cols[4].width as usize,
                    )
                    .fg(MINT),
                )
            }
        }
        if let Some(m) = items.get(self.pos) {
            details(f, detail, c, m, wide)
        }
        for (i, s) in tips.into_iter().enumerate() {
            line(f, foot, i as u16, s)
        }
    }
}
fn details(f: &mut Frame, a: Rect, c: &Catalog, m: &Value, wide: bool) {
    let xs = c.instances(m);
    let runtime = |x: &Value| {
        let mut label = format!(
            "×{}  {} ctx",
            number(&x["parallel"]),
            number(&x["contextLength"])
        );
        if !c.source.api() {
            label.push_str("  ");
            label.push_str(&activity::state(x));
        }
        label
    };
    let max = number(&m["maxContextLength"]);
    let q = text(&m["quantization"], "name");
    let metadata = format!("{q}  {}  {} {max}", disk(m), tr!(max_ctx));

    // In a short split pane, reserve one unbordered line for the selection.
    if a.height == 1 {
        let summary = match xs.first() {
            Some(x) => format!("{}  ·  {metadata}", runtime(x)),
            None => metadata,
        };
        line(f, a, 0, fit(&summary, a.width as usize).fg(MINT));
        return;
    }
    let state = if c.unknown(m) {
        tr!(unknown_state).into()
    } else if xs.is_empty() {
        tr!(not_loaded).into()
    } else {
        tr!(loaded, xs.len())
    };
    let title = fit(
        &tr!(details, state = state),
        a.width.saturating_sub(4) as usize,
    );
    let mut lines = Vec::new();
    // Put active settings ahead of potentially multi-line names and metadata.
    if let Some(x) = xs.first() {
        lines.push(Line::from(
            fit(&runtime(x), a.width.saturating_sub(2) as usize).fg(MINT),
        ));
    }
    lines.push(Line::from(text(m, "modelKey").bold().fg(MINT)));
    if c.source.api() && wide && !field(m, "type").is_empty() {
        lines.push(Line::from(text(m, "type").fg(BLUE)))
    }
    if wide && a.height >= 14 {
        let format = text(m, "format");
        lines.push(Line::from(text(m, "displayName").fg(DIM)));
        lines.push(Line::default());
        for (k, v) in [
            (tr!(format), format),
            (tr!(quant), q),
            (tr!(disk), disk(m)),
            (tr!(max_ctx), max),
        ] {
            lines.push(Line::from(vec![format!("{k}  ").fg(DIM), v.fg(BLUE)]))
        }
        lines.push(Line::default());
    } else {
        lines.push(Line::from(metadata.fg(BLUE)))
    }
    for (index, x) in xs.iter().enumerate() {
        if index > 0 {
            lines.push(Line::from(runtime(x).fg(MINT)));
        }
        lines.push(Line::from(format!("ID  {}", text(x, "identifier")).fg(DIM)));
    }
    if wide && !c.source.api() {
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

pub fn dashboard(connection: &Connection) -> Result<()> {
    screen(|t| {
        busy(t, "LM Studio", tr!(reading))?;
        let mut c = connection.catalog()?;
        let mut v = View::default();
        loop {
            v.stats = Stats::get(&c.source);
            let mut last = Instant::now();
            let (b, selected) = loop {
                let items = v.items(&c);
                v.pos = v.pos.min(items.len().saturating_sub(1));
                t.draw(|f| v.draw(f, &c, &items))?;
                if !event::poll(Duration::from_secs(3))? {
                    v.stats = Stats::get(&c.source);
                    last = Instant::now();
                    continue;
                }
                let key = event_key(t)?;
                let size = t.size()?;
                if size.width < 32 || size.height < 10 {
                    if matches!(key, K::Char('q' | '\x03')) {
                        return Ok(());
                    }
                    continue;
                }
                if key == K::Char('\x03') {
                    return Ok(());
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
                    K::Char('?') => {
                        notice(t, tr!(help), &i18n::guide(&c.source))?;
                        continue;
                    }
                    K::Char('L') => {
                        if let Err(e) = i18n::picker(t) {
                            if e.to_string() != tr!(canceled) {
                                notice(t, tr!(language), &e.to_string())?
                            }
                        }
                        continue;
                    }
                    K::Char(
                        'F' | 'w' | 'q' | 'r' | 'D' | 'U' | 'n' | 'i' | 'd' | 'z' | 's' | 'u' | 'p'
                        | 'e',
                    )
                    | K::Enter => {
                        let b = if let K::Char(ch) = key { ch as u8 } else { 13 };
                        break (b, items.get(v.pos).copied().cloned());
                    }
                    _ => (),
                }
                if last.elapsed() > Duration::from_secs(5) {
                    v.stats = Stats::get(&c.source);
                    last = Instant::now()
                }
            };
            if b == b'q' {
                return Ok(());
            }
            if b != b'r' {
                if let Err(e) = action(
                    connection,
                    t,
                    b,
                    &c,
                    selected.as_ref(),
                    #[cfg(unix)]
                    &mut v.history,
                ) {
                    if e.to_string() != tr!(canceled) {
                        notice(t, tr!(stopped_action), &e.to_string())?
                    }
                }
            }
            busy(t, "LM Studio", tr!(refreshing))?;
            c = connection.catalog()?;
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
        let current = prior
            .map(|p| tr!(current, p["contextLength"], p["parallel"]))
            .unwrap_or_default();
        let form = Form {
            model: text(m, "modelKey"),
            current,
            max,
            estimate,
            fields: &fields,
            pos,
            error,
        };
        t.draw(|f| form.draw(f))?;
        let key = event_key(t)?;
        let size = t.size()?;
        if (size.width < 32 || size.height < 10) && !matches!(key, K::Esc | K::Char('q' | '\x03')) {
            continue;
        }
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
                    error = tr!(range)
                } else if pos == 0 {
                    pos = 1;
                    error = ""
                } else if p == 0 {
                    error = tr!(min_parallel)
                } else {
                    return Ok(Some((n, p.into())));
                }
                replace = true;
            }
            _ => (),
        }
    }
}

struct Form<'a> {
    model: String,
    current: String,
    max: u64,
    estimate: bool,
    fields: &'a [String; 2],
    pos: usize,
    error: &'a str,
}
impl Form<'_> {
    fn draw(&self, f: &mut Frame) {
        if too_small(f) {
            return;
        }
        let area = center(f.area(), 76, 15);
        let title = if self.estimate {
            tr!(estimate)
        } else {
            tr!(settings)
        };
        let b = panel(title, MINT);
        let r = b.inner(area);
        f.render_widget(b, area);
        let w = r.width as usize;
        let compact = r.height < 11 || w < 58;
        let max = if self.max == u32::MAX as u64 {
            "—".to_owned()
        } else {
            self.max.to_string()
        };
        let maximum = tr!(maximum, current = self.current, max = max);
        let info = if cells(&maximum) > w {
            format!("1 … {max}")
        } else {
            maximum
        };
        line(f, r, 0, fit(&self.model, w).fg(TEXT));
        line(f, r, 1, info.fg(DIM));
        for (i, name) in [tr!(context), tr!(parallel)].iter().enumerate() {
            let hot = self.pos == i;
            let label = if cells(name) + 16 > w {
                [tr!(length), tr!(parallel_short)][i]
            } else {
                name
            };
            let value = format!(
                "{} {label}  {}{}",
                if hot { "›" } else { " " },
                self.fields[i],
                if hot { "▏" } else { "" }
            );
            line(
                f,
                r,
                if compact {
                    2 + i as u16
                } else {
                    3 + 2 * i as u16
                },
                if hot {
                    value.fg(MINT).bg(PICK).bold()
                } else {
                    value.fg(TEXT)
                },
            );
        }
        let hint = if self.pos == 0 {
            tr!(next)
        } else {
            tr!(review)
        };
        let mut y = if compact { 4 } else { 6 };
        let errors = wrap_cells(self.error, w);
        let keys = wrap_cells(hint, w);
        let tips = wrap_cells(tr!(edit_hint), w);
        for s in errors.iter() {
            line(f, r, y, s.clone().fg(GOLD));
            y += 1
        }
        if y as usize + keys.len() + tips.len() <= r.height as usize {
            for s in tips {
                line(f, r, y, s.fg(DIM));
                y += 1
            }
        } else if y as usize + keys.len() < r.height as usize {
            line(f, r, y, "0–9  ← →  Tab".fg(DIM));
            y += 1;
        }
        for s in keys {
            line(f, r, y, s.fg(BLUE));
            y += 1
        }
    }
}
fn too_small(f: &mut Frame) -> bool {
    let a = f.area();
    if a.width < 32 || a.height < 10 {
        f.render_widget(
            Paragraph::new(tr!(resize))
                .fg(GOLD)
                .wrap(Wrap { trim: false }),
            a,
        );
        true
    } else {
        false
    }
}
fn wrap_cells(text: &str, w: usize) -> Vec<String> {
    let mut out = vec![];
    let mut rest = text;
    loop {
        let mut end = 0;
        let mut space = None;
        for (i, c) in rest.char_indices() {
            let next = i + c.len_utf8();
            if cells(&rest[..next]) > w {
                break;
            }
            if c.is_whitespace() && i > 0 {
                space = Some(i)
            }
            end = next;
        }
        if end == rest.len() {
            break;
        }
        let split = space.unwrap_or(end);
        out.push(rest[..split].to_owned());
        rest = rest[split..].trim_start();
    }
    out.push(rest.into());
    out
}
pub fn busy(t: &mut Screen, title: &str, msg: &str) -> Result<()> {
    t.draw(|f| {
        draw_page(f, title, &rows(msg), "", &mut 0);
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
    t.draw(|f| bottom = draw_page(f, title, rows, footer, offset))?;
    Ok(bottom)
}
fn draw_page(
    f: &mut Frame,
    title: &str,
    rows: &[(String, Color)],
    footer: &str,
    offset: &mut usize,
) -> bool {
    if too_small(f) {
        return false;
    }
    let width = if footer.is_empty() { 72 } else { 88 };
    let w = f.area().width.min(width) as usize - 4;
    let mut lines = vec![];
    let heading = if cells(title) > w {
        for part in wrap_cells(title, w) {
            lines.push(Line::from(part).fg(MINT).bold())
        }
        "lmsdeck"
    } else {
        title
    };
    for (s, color) in rows {
        for part in s
            .lines()
            .chain(s.is_empty().then_some(""))
            .flat_map(|l| wrap_cells(l, w))
        {
            lines.push(Line::from(part).fg(*color))
        }
    }
    let mut hints = vec![];
    let keys = if let Some((input, keys)) = footer.split_once('\n') {
        let value = if cells(input) > w {
            let mut tail = String::new();
            for c in input.chars().rev() {
                if cells(&tail) + cells(&c.to_string()) > w - 1 {
                    break;
                }
                tail.insert(0, c);
            }
            format!("…{tail}")
        } else {
            input.into()
        };
        hints.push(value);
        keys
    } else {
        footer
    };
    let parts = keys.split("  ").map(str::to_owned).collect::<Vec<_>>();
    for part in pack(&parts, w) {
        hints.extend(wrap_cells(&part, w))
    }
    let a = center(
        f.area(),
        width,
        (lines.len() + hints.len() + 4).min(u16::MAX as usize) as u16,
    );
    let b = panel(heading, MINT);
    let r = b.inner(a);
    f.render_widget(b, a);
    let h = (r.height as usize).saturating_sub(hints.len() + 1);
    let limit = lines.len().saturating_sub(h);
    *offset = (*offset).min(limit);
    for (i, l) in lines.into_iter().skip(*offset).take(h).enumerate() {
        line(f, r, i as u16, l)
    }
    if limit > 0 {
        let mut scroll = tr!(scroll, *offset + 1, limit + 1);
        if cells(&scroll) > w {
            scroll = format!("↑↓ {}/{}", *offset + 1, limit + 1)
        }
        line(f, r, h as u16, scroll.fg(DIM))
    }
    for (i, hint) in hints.into_iter().enumerate() {
        line(f, r, (h + 1 + i) as u16, hint.fg(MINT).bold())
    }
    h > 0 && *offset == limit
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
        page(t, title, &rows(msg), tr!(return_list), &mut offset)?;
        if matches!(
            nav(t, &mut offset)?,
            K::Esc | K::Enter | K::Char('q' | '?' | '\x03')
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
            &format!("› {s}▏\n{}", tr!(enter_code)),
            &mut offset,
        )?;
        match nav(t, &mut offset)? {
            K::Esc | K::Char('\x03') => return Err(tr!(canceled).into()),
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
        let end = page(t, tr!(confirm), &rows(msg), tr!(yes_no), &mut offset)?;
        match nav(t, &mut offset)? {
            K::Char('y') if end => return Ok(true),
            K::Esc | K::Enter | K::Char('n' | 'q' | '\x03') => return Ok(false),
            _ => (),
        }
    }
}
pub fn refresh_job(t: &mut Screen, msg: &str) -> Result<bool> {
    let mut offset = 0;
    loop {
        page(
            t,
            tr!(install),
            &rows(msg),
            &format!("r {}  Esc {}", tr!(refresh), tr!(back)),
            &mut offset,
        )?;
        match nav(t, &mut offset)? {
            K::Char('r') => return Ok(true),
            K::Esc | K::Enter | K::Char('q' | '\x03') => return Ok(false),
            _ => (),
        }
    }
}
pub fn install(t: &mut Screen) -> Result<()> {
    let s = input(t, tr!(install), tr!(install_prompt))?;
    if s.is_empty() {
        return Ok(());
    }
    download(t, &s)
}
pub fn download(t: &mut Screen, s: &str) -> Result<()> {
    let mut cmd = lms()?;
    cmd.args(["get", "--select", safe_arg(s)?]);
    {
        let mut writer = guard::Scope::Local.prepare()?.acquire()?;
        writer.mark()?;
        transfer::select(t, cmd, s)?;
    }
    notice(t, tr!(download_done), s)
}

pub enum Decision {
    Edit,
    Cancel,
    Apply,
}
fn table_row(label: &str, before: &str, after: &str, change: &str) -> String {
    let mut s = String::new();
    for v in [label, before, after] {
        s.push_str(v);
        s.push_str(&" ".repeat(16usize.saturating_sub(cells(v)).max(1)))
    }
    s.push_str(change);
    s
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
                        tr!(base)
                    } else {
                        tr!(release_first)
                    },
                    text(p, "identifier"),
                    text(p, "status")
                ),
                GOLD,
            ));
        } else {
            lines.push((tr!(keep).into(), DIM))
        }
        lines.push((
            table_row(tr!(metric), tr!(before), tr!(after), tr!(change)),
            BLUE,
        ));
        for (label, key, n) in [
            (tr!(length), "contextLength", self.ctx),
            (tr!(parallel_short), "parallel", self.parallel),
        ] {
            let old = self.old.and_then(|p| p[key].as_u64());
            let before = old.map(|i| i.to_string()).unwrap_or_else(|| "—".into());
            let diff = old
                .map(|i| format!("{:+}", n as i128 - i as i128))
                .unwrap_or_else(|| "—".into());
            lines.push((table_row(label, &before, &n.to_string(), &diff), TEXT))
        }
        let prev = self.previous.and_then(|a| a.total);
        for (label, a, b) in [
            (tr!(total_est), prev, x.total),
            (tr!(gpu_est), self.previous.and_then(|a| a.gpu), x.gpu),
        ] {
            let delta = if self.old.is_none() { Some(0.) } else { a };
            lines.push((table_row(label, &gib(a), &gib(b), &change(delta, b)), MINT))
        }
        let baseline = if self.old.is_none() { Some(0.) } else { prev };
        let delta = x.total.zip(baseline).map(|(b, a)| b - a);
        lines.push((tr!(includes_gpu).into(), DIM));
        for (i, s) in estimate::memory(delta).into_iter().enumerate() {
            lines.push((s, if i == 0 { BLUE } else { DIM }))
        }
        if !x.success {
            lines.push((tr!(estimate_error).into(), GOLD))
        } else if x.report.contains("fail to load") {
            lines.push((tr!(guard_warning).into(), GOLD));
            if self.old.is_some() {
                lines.push((tr!(before_unload).into(), GOLD))
            }
        } else if x.warning() {
            lines.push((tr!(no_guard).into(), GOLD))
        } else {
            lines.push((tr!(likely).into(), MINT))
        }
        if self.old.is_some() && !self.estimate {
            lines.push((tr!(reload_warn).into(), DIM))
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
                tr!(back_compare)
            } else if allow {
                tr!(apply)
            } else {
                tr!(edit)
            };
            let end = page(
                t,
                if raw { tr!(raw) } else { tr!(compare) },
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
                    let warning = tr!(retry_guard);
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
    fn localized_text_wraps_without_loss() {
        for &(code, _) in i18n::LANGUAGES {
            let data = std::fs::read_to_string(format!("locales/{code}.json")).unwrap();
            let messages: std::collections::BTreeMap<String, String> =
                serde_json::from_str(&data).unwrap();
            for (key, value) in messages {
                for text in value.lines() {
                    for width in [28, 44, 76, 84] {
                        let lines = wrap_cells(text, width);
                        assert!(
                            lines.iter().all(|l| cells(l) <= width),
                            "{code} {key} at {width}"
                        );
                        assert_eq!(
                            lines.concat().split_whitespace().collect::<String>(),
                            text.split_whitespace().collect::<String>(),
                            "{code} {key}"
                        );
                    }
                }
            }
        }
    }
    pub(super) fn screen_sizes() -> Vec<(u16, u16)> {
        let mut sizes = vec![
            (80, 10),
            (101, 14),
            (102, 10),
            (102, 15),
            (160, 10),
            (32, 24),
            (101, 19),
            (80, 15),
            (64, 10),
            (102, 20),
            (59, 15),
            (120, 24),
            (80, 24),
            (48, 16),
            (32, 10),
            (24, 8),
        ];
        if std::env::var("LMSDECK_TEST_ALL_SIZES").as_deref() == Ok("1") {
            for width in 32..=160 {
                sizes.extend([10, 14, 15, 19, 20, 24].map(|h| (width, h)));
            }
            sizes.sort_unstable();
            sizes.dedup();
        }
        sizes
    }
    #[test]
    fn api_bindings_and_layout() {
        let mut v = View::default();
        for &(language, _) in i18n::LANGUAGES {
            i18n::select(language).unwrap();
            for kind in [api::Kind::Native, api::Kind::Legacy, api::Kind::OpenAI] {
                let id = "模型/large-α-test".repeat(6);
                let active = match kind {
                    api::Kind::OpenAI => vec![],
                    _ => vec![json!({"modelKey":id,"identifier":"test","contextLength":131072})],
                };
                let c = Catalog::new(
                    vec![json!({"modelKey":id,"publisher":"例","type":"llm"})],
                    active,
                    Source::Api(
                        kind,
                        "https://server.example:4443/long/reverse-proxy/prefix".into(),
                    ),
                );
                let keys = i18n::bindings(&c.source);
                assert!(!keys
                    .iter()
                    .any(|(key, _)| matches!(*key, "D" | "d" | "p" | "s" | "U" | "e" | "u")));
                assert!(keys.iter().any(|(k, _)| *k == "n"));
                assert_eq!(
                    keys.iter().any(|(k, _)| *k == "F"),
                    kind == api::Kind::Native
                );
                v.stats = Stats::get(&c.source);
                assert!(v.stats.ram.is_none() && v.stats.storage.is_none());
                for (w, h) in screen_sizes() {
                    let mut t = ratatui::Terminal::new(TestBackend::new(w, h)).unwrap();
                    let frame = t.draw(|f| v.draw(f, &c, &v.items(&c))).unwrap();
                    let screen = frame
                        .buffer
                        .content
                        .iter()
                        .map(|c| c.symbol())
                        .collect::<String>();
                    if w >= 32 && h >= 10 {
                        assert!(screen.contains(kind.label()), "{language} {w}x{h} {screen}");
                        assert!(!screen.contains("null"));
                        assert_eq!(
                            screen.contains("131072"),
                            kind != api::Kind::OpenAI,
                            "{language} {w}x{h} {screen}"
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn responsive() {
        let m = json!({"modelKey":"publisher/long-model-name-7b","displayName":"Sample Text Model 7B","format":"gguf","quantization":{"name":"Q4_K_M"},"sizeBytes":119200000000u64,"maxContextLength":262144});
        let mut x = m.clone();
        x["status"] = json!("idle");
        x["identifier"] = json!("local");
        x["contextLength"] = json!(131072);
        x["parallel"] = json!(2);
        let c = Catalog {
            models: vec![m],
            active: vec![x],
            source: Source::Local,
        };
        let mut v = View {
            stats: Stats {
                wired: Some(48.2),
                ram: Some(128.),
                storage: Some(storage::Disk {
                    total: 4_000_000_000_000,
                    used: 3_900_000_000_000,
                    free: 100_000_000_000,
                }),
            },
            ..View::default()
        };
        for &(code, _) in i18n::LANGUAGES {
            i18n::select(code).unwrap();
            v.query.clear();
            for (w, h) in screen_sizes() {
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
                    assert!(rows.contains("119.2 GB"), "{code} {w}×{h}\n{rows}")
                }
                if w >= 32 {
                    assert!(rows.contains("131072"), "{code} {w}×{h}\n{rows}");
                    let normalize = |s: &str| s.split_whitespace().collect::<String>();
                    for key in [
                        format!("? {}", tr!(help_short)),
                        format!("n {}", tr!(new_models)),
                        format!("q {}", tr!(quit)),
                    ] {
                        assert!(
                            normalize(&rows).contains(&normalize(&key)),
                            "{code} {key} {rows}"
                        );
                    }
                    assert!(!normalize(&rows).contains(&normalize(&format!("L {}", tr!(language)))));
                    assert!(i18n::bindings(&c.source).contains(&("L", tr!(language))));
                    let undo_bar = shortcuts(w as usize, &c, c.models.first(), true);
                    assert!(undo_bar.iter().all(|line| line.width() <= w as usize));
                    if w >= 48 {
                        let text: String = undo_bar.iter().map(ToString::to_string).collect();
                        for key in [
                            format!("z {}", tr!(undo_short)),
                            format!("n {}", tr!(new_models)),
                        ] {
                            assert!(
                                normalize(&text).contains(&normalize(&key)),
                                "{code} {w} {text}"
                            );
                        }
                    }
                    v.search = true;
                    v.query = "日本語🦀".repeat(40);
                    t.draw(|f| v.draw(f, &c, &[])).unwrap();
                    v.search = false;
                    v.query.clear();
                    for pos in 0..2 {
                        let form = Form {
                            model: "長".repeat(100),
                            current: tr!(current, 262144, 12),
                            max: 1048576,
                            estimate: pos == 0,
                            fields: &["1234567890".into(), "4294967295".into()],
                            pos,
                            error: [tr!(range), tr!(min_parallel)][pos],
                        };
                        assert!(
                            cells([tr!(estimate), tr!(settings)][pos]) <= w as usize - 4,
                            "{code}"
                        );
                        t.draw(|f| form.draw(f)).unwrap();
                    }
                    let msg = format!(
                        "{}\n{}\n{}\nEND",
                        i18n::help(),
                        tr!(retry_guard),
                        "模型".repeat(80)
                    );
                    let body = super::rows(&msg);
                    for footer in [
                        tr!(apply),
                        tr!(edit),
                        tr!(yes_no),
                        tr!(return_list),
                        &format!("› {}XYZ▏\n{}", "語".repeat(80), tr!(enter_code)),
                    ] {
                        let mut off = 0;
                        t.draw(|f| assert!(!draw_page(f, tr!(compare), &body, footer, &mut off)))
                            .unwrap();
                        off = usize::MAX;
                        let frame = t
                            .draw(|f| assert!(draw_page(f, tr!(compare), &body, footer, &mut off)))
                            .unwrap();
                        let screen = frame
                            .buffer
                            .content
                            .iter()
                            .map(|c| c.symbol())
                            .collect::<String>();
                        assert!(screen.contains("END"));
                        if footer.starts_with('›') {
                            assert!(screen.contains("XYZ▏"))
                        }
                        for key in footer.lines().last().unwrap().split("  ") {
                            assert!(
                                normalize(&screen).contains(&normalize(key)),
                                "{code} {key} {screen}"
                            )
                        }
                    }
                }

                t.draw(|f| v.draw(f, &c, &[])).unwrap();
            }
            v.query = "PUBLISHER".into();
            assert_eq!(v.items(&c).len(), 1);
            v.query = "missing".into();
            assert!(v.items(&c).is_empty());
        }
    }
}
