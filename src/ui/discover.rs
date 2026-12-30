//! A read-only Hub browser until the user explicitly continues from a detail page.
use super::*;
use hub::catalog::{Entry, Query, Scope, SCOPES};

#[derive(Default)]
struct Browser {
    query: Query,
    items: Vec<Entry>,
    pos: usize,
    hide_matches: bool,
}

fn scope_name(scope: Scope) -> String {
    format!("{} · {}", scope.owner.unwrap_or(tr!(hub_all)), scope.format)
}

fn heading(width: usize, count: usize, pos: usize) -> Line<'static> {
    let counter = format!(" {} / {count} ", if count == 0 { 0 } else { pos + 1 });
    let label = format!(" {} ", tr!(new_models));
    let mut title = Line::default();
    if cells(&label) + 16 + counter.len() <= width {
        title.push_span(label.fg(BG).bg(MINT).bold());
    }
    title.push_span("  Hugging Face".fg(TEXT).bold());
    title.push_span(" ".repeat(width.saturating_sub(title.width() + counter.len())));
    title.push_span(counter.fg(DIM));
    title
}

fn guide() -> String {
    [
        ("↑↓ / j k", tr!(select)),
        ("g / G", tr!(jump)),
        ("Enter", tr!(hub_details)),
        ("Tab", tr!(hub_source)),
        ("/", tr!(hub_search)),
        ("s", tr!(hub_sort)),
        ("m", tr!(hub_match_toggle)),
        ("r", tr!(refresh)),
        ("Esc", tr!(back)),
    ]
    .into_iter()
    .map(|(k, v)| format!("{k:<10} {v}"))
    .chain([
        String::new(),
        tr!(hub_match_note).into(),
        tr!(hub_prompt).into(),
    ])
    .collect::<Vec<_>>()
    .join("\n")
}

impl Browser {
    fn visible(&self) -> Vec<&Entry> {
        self.items
            .iter()
            .filter(|row| !(self.hide_matches && row.matched))
            .collect()
    }

    fn filters(&self, width: usize) -> Vec<Line<'static>> {
        let source = scope_name(self.query.scope);
        let sort = if self.query.popular {
            tr!(hub_popular)
        } else {
            tr!(hub_new)
        };
        let mut rows = vec![shortcut("Tab", &source, false)];
        let mut add = |entry: Line<'static>| {
            let prev = rows.last_mut().unwrap();
            if prev.width() + entry.width() + 3 <= width {
                join_keys(prev, entry, 3);
            } else {
                rows.push(entry);
            }
        };
        add(shortcut("s", sort, false));
        if self.hide_matches || self.items.iter().any(|r| r.matched) {
            let label = if self.hide_matches {
                tr!(hub_show)
            } else {
                tr!(hub_hide)
            };
            add(shortcut("m", label, false));
        }
        if !self.query.term.is_empty() {
            add(shortcut(
                "/",
                &fit(&self.query.term, width.min(40) - 4),
                false,
            ));
        }
        rows
    }

    fn draw(&self, f: &mut Frame, items: &[&Entry]) -> usize {
        let area = f.area();
        f.render_widget(Block::new().bg(BG).fg(TEXT), area);
        if too_small(f) {
            return 0;
        }
        let width = area.width as usize;
        let controls = self.filters(width);
        let mut end = shortcut("?", tr!(help_short), false);
        join_keys(&mut end, shortcut("Esc", tr!(back), false), 2);
        let footer = if items.is_empty() {
            key_bar(
                width,
                shortcut("/", tr!(hub_search), true),
                &[("r", tr!(refresh))],
                end,
            )
        } else {
            key_bar(
                width,
                shortcut("Enter", tr!(hub_details), true),
                &[
                    ("/", tr!(hub_search)),
                    ("↑↓", tr!(select)),
                    ("r", tr!(refresh)),
                ],
                end,
            )
        };
        let gap = usize::from(area.height >= 16);
        let top = 1 + gap + controls.len() + gap;
        let bottom = area.height as usize - footer.len() - gap;
        let height = bottom - top - 1;

        line(f, area, 0, heading(width, items.len(), self.pos));
        for (i, control) in controls.into_iter().enumerate() {
            line(f, area, (1 + gap + i) as u16, control);
        }
        for (i, tip) in footer.into_iter().rev().enumerate() {
            line(f, area, area.height - 1 - i as u16, tip);
        }
        let table = Rect::new(area.x, area.y + top as u16, area.width, (height + 1) as u16);
        let owner = if self.query.scope.owner.is_none() && width >= 60 {
            (area.width / 4).min(28)
        } else {
            0
        };
        let date = if !self.query.popular || width >= 78 {
            12
        } else {
            0
        };
        // A second metric is useful only when it leaves room for the name.
        let dl = if self.query.popular
            || (width >= 78 + owner as usize && items.iter().any(|v| v.downloads.is_some()))
        {
            11
        } else {
            0
        };
        let mark = if items.iter().any(|row| row.matched) {
            4
        } else {
            2
        };
        let [cursor, name, publisher, created, downloads] = Layout::horizontal([
            Constraint::Length(mark),
            Constraint::Fill(1),
            Constraint::Length(owner),
            Constraint::Length(date),
            Constraint::Length(dl),
        ])
        .areas(table);
        f.render_widget(
            Block::new().bg(PANEL),
            Rect::new(table.x, table.y, table.width, 1),
        );
        for (col, label) in [
            (name, tr!(model)),
            (publisher, tr!(hub_owner)),
            (created, tr!(hub_date)),
            (downloads, tr!(hub_downloads)),
        ] {
            if col.width > 0 {
                line(
                    f,
                    col,
                    0,
                    fit(label, col.width as usize - 1).fg(BLUE).bold(),
                );
            }
        }
        if items.is_empty() {
            let msg = if self.items.is_empty() {
                tr!(no_public)
            } else {
                tr!(hub_hidden)
            };
            for (idx, s) in wrap_cells(msg, width - 2)
                .into_iter()
                .take(height)
                .enumerate()
            {
                line(f, table, 1 + idx as u16, format!(" {s}").fg(GOLD));
            }
        }
        let start = self
            .pos
            .saturating_sub(height / 2)
            .min(items.len().saturating_sub(height));
        let mut previous = "";
        for (i, item) in items.iter().enumerate().skip(start).take(height) {
            let y = (1 + i - start) as u16;
            let selected = i == self.pos;
            if selected {
                f.render_widget(
                    Block::new().bg(PICK),
                    Rect::new(table.x, table.y + y, table.width, 1),
                );
            }
            let (author, model) = item.names();
            let mut prefix = Line::from(if selected { "▌ " } else { "  " });
            if item.matched {
                prefix.push_span("✓".fg(GOLD).bold());
            }
            line(f, cursor, y, prefix.fg(MINT));
            let model = fit(model, name.width as usize - 1);
            line(
                f,
                name,
                y,
                if selected {
                    model.fg(MINT).bold()
                } else {
                    model.fg(TEXT)
                },
            );
            if owner > 0 {
                line(f, publisher, y, fit(author, owner as usize - 1).fg(DIM));
            }
            // A single date per group keeps same-day uploads easy to scan.
            if date > 0 && (self.query.popular || previous != item.created) {
                line(f, created, y, item.created.clone().fg(DIM));
            }
            previous = &item.created;
            if dl > 0 {
                let n = item.downloads.map_or_else(|| "—".into(), |v| v.to_string());
                line(
                    f,
                    downloads,
                    y,
                    fit(&n, dl as usize - 1).fg(if self.query.popular { BLUE } else { DIM }),
                );
            }
        }
        height
    }

    fn refresh(&mut self, t: &mut Screen, inventory: &Catalog, next: Query) -> Result<bool> {
        let title = format!("Hugging Face  ·  {}", scope_name(next.scope));
        let info = rows(tr!(fetching));
        let mut redraw = true;
        let result = next.fetch(inventory, || {
            if redraw {
                page(t, &title, &info, &format!("Esc {}", tr!(back)), &mut 0)?;
                redraw = false;
            }
            if event::poll(Duration::from_millis(60))? {
                match event_key(t)? {
                    K::Esc | K::Char('q' | '\x03') => return Ok(true),
                    K::Null => redraw = true,
                    _ => (),
                }
            }
            Ok(false)
        });
        match result {
            Ok(Some(items)) => {
                let selected = (self.query == next)
                    .then(|| self.visible().get(self.pos).map(|v| v.id.clone()))
                    .flatten();
                self.query = next;
                self.items = items;
                self.pos = selected
                    .and_then(|id| self.visible().iter().position(|v| v.id == id))
                    .unwrap_or(0);
                Ok(true)
            }
            Ok(None) => Ok(false),
            Err(e) => {
                notice(t, "Hugging Face", &e.to_string())?;
                Ok(false)
            }
        }
    }
}

fn draw_sources(f: &mut Frame, current: usize) {
    if too_small(f) {
        return;
    }
    let a = center(f.area(), 54, 10);
    let b = panel(tr!(hub_source), MINT);
    let r = b.inner(a);
    f.render_widget(b, a);
    for (i, scope) in SCOPES.iter().enumerate() {
        let y = i as u16 + 1;
        let selected = i == current;
        if selected {
            f.render_widget(Block::new().bg(PICK), Rect::new(r.x, r.y + y, r.width, 1));
        }
        let prefix = if selected { "› " } else { "  " };
        let s = format!("{prefix}{}", scope_name(*scope));
        line(f, r, y, s.fg(if selected { MINT } else { TEXT }));
    }
    let hint = format!("↑↓  {}", tr!(enter_code));
    for (i, s) in wrap_cells(&hint, r.width as usize).into_iter().enumerate() {
        line(f, r, 6 + i as u16, s.fg(DIM));
    }
}
fn choose_source(t: &mut Screen, scope: Scope) -> Result<Option<Scope>> {
    let mut pos = SCOPES.iter().position(|s| *s == scope).unwrap_or(0);
    loop {
        t.draw(|f| draw_sources(f, pos))?;
        match event_key(t)? {
            K::Esc | K::Char('q' | '\x03') => return Ok(None),
            K::Enter if t.size()?.width >= 32 && t.size()?.height >= 10 => {
                return Ok(Some(SCOPES[pos]))
            }
            K::Up | K::BackTab | K::Char('k') => pos = (pos + SCOPES.len() - 1) % SCOPES.len(),
            K::Down | K::Tab | K::Char('j') => pos = (pos + 1) % SCOPES.len(),
            _ => (),
        }
    }
}

fn description(e: &Entry, s: &Source) -> Vec<(String, Color)> {
    let mut lines = vec![
        (e.url(), MINT),
        (String::new(), TEXT),
        (format!("{}  {}", tr!(hub_owner), e.names().0), TEXT),
        (format!("{}  {}", tr!(hub_date), e.created), TEXT),
        (
            format!(
                "{}  {}",
                tr!(hub_downloads),
                e.downloads.map_or_else(|| "—".into(), |d| d.to_string())
            ),
            TEXT,
        ),
        (
            format!(
                "{}  {}",
                tr!(hub_license),
                e.license.as_deref().unwrap_or("—")
            ),
            TEXT,
        ),
    ];
    if e.matched {
        lines.push((tr!(hub_match_note).into(), BLUE));
    }
    lines.extend([(String::new(), DIM), (tr!(hub_check).to_owned(), GOLD)]);
    if !s.can_install() {
        lines.push((s.note().into(), DIM));
    } else if let Source::Api(_, host) = s {
        lines.push((format!("LM Studio  ·  {host}"), BLUE));
    } else {
        lines.push(("lms get --select".into(), DIM));
    }
    lines
}

fn detail(t: &mut Screen, e: &Entry, source: &Source) -> Result<bool> {
    let info = description(e, source);
    let footer = if source.can_install() {
        format!("i {}  Esc {}", tr!(install), tr!(back))
    } else {
        format!("Esc {}", tr!(back))
    };
    let mut offset = 0;
    loop {
        let end = page(t, tr!(hub_details), &info, &footer, &mut offset)?;
        match nav(t, &mut offset)? {
            K::Esc | K::Char('q' | '\x03') => return Ok(false),
            K::Char('i') if end && source.can_install() => return Ok(true),
            K::Char('i') | K::Enter if !end => offset += 4,
            _ => (),
        }
    }
}

pub(crate) fn browse(t: &mut Screen, connection: &Connection, initial: &Catalog) -> Result<()> {
    let mut browser = Browser::default();
    let mut inventory = initial;
    let mut refreshed;
    if !browser.refresh(t, inventory, Query::default())? {
        return Ok(());
    }
    loop {
        let items = browser.visible();
        let mut page_size = 0;
        t.draw(|f| page_size = browser.draw(f, &items))?;
        let key = event_key(t)?;
        if matches!(key, K::Esc | K::Char('q' | '\x03')) {
            return Ok(());
        }
        if page_size == 0 {
            continue;
        }
        let mut next = browser.query.clone();
        let last = items.len().saturating_sub(1);
        match key {
            K::Char('j') | K::Down => browser.pos = (browser.pos + 1).min(last),
            K::Char('k') | K::Up => browser.pos = browser.pos.saturating_sub(1),
            K::PageDown => browser.pos = (browser.pos + page_size).min(last),
            K::PageUp => browser.pos = browser.pos.saturating_sub(page_size),
            K::Home | K::Char('g') => browser.pos = 0,
            K::End | K::Char('G') => browser.pos = last,
            K::Char('?') => notice(t, tr!(help), &guide())?,
            K::Char('m') => {
                browser.hide_matches = !browser.hide_matches;
                browser.pos = 0;
            }
            K::Char('s') => next.popular = !next.popular,
            K::Tab => {
                if let Some(scope) = choose_source(t, next.scope)? {
                    next.scope = scope;
                }
            }
            K::Char('/') => {
                let prompt = format!("{}\n{}", scope_name(next.scope), tr!(hub_prompt));
                match input(t, tr!(hub_search), &prompt) {
                    Ok(term) => next.term = term,
                    Err(e) if e.to_string() == tr!(canceled) => continue,
                    Err(e) => return Err(e),
                }
            }
            K::Char('r') => {
                busy(t, "LM Studio", tr!(refreshing))?;
                match connection.catalog() {
                    Ok(new) => {
                        refreshed = new;
                        inventory = &refreshed;
                    }
                    Err(e) => {
                        notice(t, "LM Studio", &e.to_string())?;
                        continue;
                    }
                }
            }
            K::Enter => {
                if let Some(entry) = items.get(browser.pos) {
                    if detail(t, entry, &inventory.source)? {
                        let url = entry.url();
                        return match connection {
                            Connection::Local => download(t, &url),
                            Connection::Api(client) => client.download_model(t, &url),
                        };
                    }
                }
            }
            _ => (),
        }
        if key == K::Char('r') || next != browser.query {
            browser.refresh(t, inventory, next)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn model(id: &str, matched: bool) -> Entry {
        Entry {
            id: id.to_owned(),
            created: "2026-12-29".into(),
            downloads: Some(123456),
            license: Some("apache-2.0".into()),
            matched,
        }
    }

    #[test]
    fn catalog_layout_in_every_language() {
        let first = format!(
            "some-publisher/First-{}-GGUF",
            "long-model-name-".repeat(10)
        );
        let mut browser = Browser {
            items: vec![model(&first, false), model("another/Second", true)],
            ..Browser::default()
        };
        for &(code, _) in i18n::LANGUAGES {
            i18n::select(code).unwrap();
            let single = |s: &str| s.split_whitespace().collect::<String>();
            for (w, h) in super::super::tests::screen_sizes() {
                let mut t = ratatui::Terminal::new(TestBackend::new(w, h)).unwrap();
                for (scope, popular, hide) in [(SCOPES[1], false, false), (SCOPES[0], true, true)] {
                    browser.query = Query {
                        scope,
                        popular,
                        term: if popular {
                            "日本語🦀".repeat(10)
                        } else {
                            String::new()
                        },
                    };
                    browser.hide_matches = hide;
                    let items = browser.visible();
                    let frame = t
                        .draw(|f| {
                            browser.draw(f, &items);
                        })
                        .unwrap();
                    if w < 32 || h < 10 {
                        continue;
                    }
                    let rows = frame
                        .buffer
                        .content
                        .chunks(w as usize)
                        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
                        .collect::<Vec<_>>();
                    let screen = rows.join("\n");
                    let header = rows
                        .iter()
                        .position(|r| r.contains("First-"))
                        .unwrap_or_else(|| panic!("{code} {w}×{h} {screen}"));
                    assert!(rows[header].contains('…'), "{code} {w}×{h} {screen}");
                    if !hide {
                        assert!(
                            rows[header + 1].contains("Second") && rows[header + 1].contains('✓'),
                            "{code} {w}×{h} {screen}"
                        );
                        assert_eq!(screen.matches("2026-12-29").count(), 1);
                    } else {
                        assert!(!screen.contains("Second"));
                    }
                    for key in [
                        "Tab",
                        "Enter",
                        "Esc",
                        "?",
                        tr!(hub_details),
                        tr!(hub_search),
                        tr!(back),
                        tr!(help_short),
                    ] {
                        assert!(
                            single(&screen).contains(&single(key)),
                            "{code} {w}×{h} {key} {screen}"
                        );
                    }
                }
                t.draw(|f| draw_sources(f, 1)).unwrap();
                t.draw(|f| {
                    browser.draw(f, &[]);
                })
                .unwrap();
            }
        }
    }

    #[test]
    fn detail_keeps_full_link_and_readonly_views_never_offer_install() {
        let item = model(&format!("person/{}-GGUF", "abc-".repeat(28)), true);
        for source in [
            Source::Local,
            Source::NoStatus,
            Source::Cache,
            Source::Api(api::Kind::OpenAI, "test".into()),
            Source::Api(api::Kind::Legacy, "test".into()),
            Source::Api(api::Kind::Native, "test".into()),
        ] {
            let lines = description(&item, &source);
            assert_eq!(lines[0].0, item.url());
            assert!(lines.iter().any(|(text, _)| text.contains("apache-2.0")));
            assert_eq!(
                lines.iter().any(|(s, _)| s == "lms get --select"),
                source == Source::Local
            );
            if !source.can_install() {
                assert!(lines.iter().any(|(s, _)| s == source.note()));
            }
        }
    }
}
