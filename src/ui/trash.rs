//! Destructive actions always start on Cancel, including after paging or a resize.
use super::*;
use event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    MouseButton, MouseEventKind,
};

const RED: Color = Color::Rgb(255, 139, 131);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Step {
    Unload,
    Choose,
    Erase,
    Undo,
    Reload,
}

impl Step {
    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Unload => (tr!(unload_first), tr!(unload_button)),
            Self::Choose => (tr!(remove_model), tr!(trash)),
            Self::Erase => (tr!(erase), tr!(erase)),
            Self::Undo => (tr!(undo_trash), tr!(restore_files)),
            Self::Reload => (tr!(files_restored), tr!(reload)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) enum Choice {
    #[default]
    Cancel,
    Primary,
    Delete,
}

pub(crate) struct Review {
    step: Step,
    rows: Vec<(String, Color)>,
}
impl Review {
    pub fn new(step: Step, name: &str) -> Self {
        Self {
            step,
            rows: vec![(clean(name), BLUE)],
        }
    }
    pub fn detail(&mut self, label: impl Into<String>) {
        self.rows.push((label.into(), TEXT));
    }
    pub fn hint(&mut self, label: impl Into<String>) {
        self.rows.push((label.into(), GOLD));
    }
    pub fn ask(&self, t: &mut Screen) -> Result<Choice> {
        let mut dialog = Dialog::default();
        loop {
            let capture = Capture;
            execute!(io::stdout(), EnableBracketedPaste, EnableMouseCapture)?;
            loop {
                let mut buttons = None;
                let area = t.draw(|f| buttons = dialog.draw(f, self))?.area;
                let event = event::read()?;
                if matches!(event, Event::Key(k) if k.kind == KeyEventKind::Press
                    && k.modifiers.contains(KeyModifiers::CONTROL) && k.code == K::Char('z'))
                {
                    drop(capture);
                    with_shell(t, suspend)?;
                    dialog.scroll(dialog.offset);
                    break;
                }
                let size = t.size()?;
                if (size.width, size.height) != (area.width, area.height) {
                    dialog.scroll(0);
                    continue;
                }
                if let Some(answer) = dialog.handle(event, buttons) {
                    return Ok(answer);
                }
            }
        }
    }
}

pub(crate) fn moved(t: &mut Screen, path: &str) -> Result<bool> {
    let mut offset = 0;
    let hints = format!("z {}  {}", tr!(undo_trash), tr!(return_list));
    loop {
        page(t, tr!(trashed), &rows(path), &hints, &mut offset)?;
        match nav(t, &mut offset)? {
            K::Char('z') => return Ok(true),
            K::Esc | K::Enter | K::Char('q' | '\x03') => return Ok(false),
            _ => {}
        }
    }
}

// Restore normal selection, scrolling and shell input even on failure or Ctrl+Z.
struct Capture;
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste);
    }
}

#[derive(Clone, Copy)]
struct Buttons {
    cancel: Rect,
    action: Rect,
    delete: Option<Rect>,
    page: usize,
    last: bool,
}
impl Buttons {
    fn hit(self, x: u16, y: u16) -> Option<Choice> {
        [
            (Some(self.cancel), Choice::Cancel),
            (Some(self.action), Choice::Primary),
            (self.delete, Choice::Delete),
        ]
        .into_iter()
        .find(|(r, _)| r.is_some_and(|r| r.y == y && (r.x..r.x + r.width).contains(&x)))
        .map(|(_, action)| action)
    }
}

#[derive(Default)]
struct Dialog {
    offset: usize,
    selected: Choice,
    pressed: Option<Choice>,
}

impl Dialog {
    fn draw(&mut self, f: &mut Frame, review: &Review) -> Option<Buttons> {
        if too_small(f) {
            return None;
        }
        let w = f.area().width.min(88) as usize - 4;
        let (title, primary) = review.step.labels();
        let mut body = Vec::new();
        for (text, color) in &review.rows {
            body.extend(wrap_cells(text, w).into_iter().map(|s| (s, *color)));
        }
        let mut hints = vec!["← → / Tab".to_string()];
        hints.extend(tr!(enter_code).split("  ").map(str::to_owned));
        let mut hints = pack(&hints, w);
        if hints.len() > 1 && f.area().height <= 14 {
            hints = vec!["← → / Tab    Enter    Esc".into()];
        }
        let left = cells(tr!(trash_cancel)) + 4;
        // Keep the same layout when Next page changes to the final actions.
        let right = cells(primary).max(cells(tr!(trash_more))) + 4;
        let extra = (review.step == Step::Choose).then(|| cells(tr!(delete_option)) + 4);
        let total = left + right + 2 + extra.map_or(0, |n| n + 2);
        let stacked = total > w;
        let button_rows = if stacked {
            2 + usize::from(extra.is_some())
        } else {
            1
        };
        let warn = review.step == Step::Erase;
        let footer = hints.len() + button_rows + 1 + usize::from(warn);
        let panel_area = center(
            f.area(),
            88,
            (body.len() + footer + 2).min(u16::MAX as usize) as u16,
        );
        let accent = if review.step == Step::Erase {
            RED
        } else {
            GOLD
        };
        let block = panel(title, accent);
        let inner = block.inner(panel_area);
        f.render_widget(block, panel_area);
        let available = inner.height as usize - footer;
        // Keep the selected model and quantization in view when paging. The
        // first page still includes the original, fully wrapped identifier.
        let page = available - usize::from(body.len() > available);
        let limit = body.len().saturating_sub(available);
        self.offset = self.offset.min(limit);
        let last = self.offset == limit;
        let pinned = usize::from(self.offset > 0);
        if pinned > 0 {
            let name = &review.rows[0].0;
            let short = name
                .rsplit_once("  ·  ")
                .and_then(|(model, quant)| {
                    let space = w.checked_sub(cells(quant) + 3).filter(|n| *n > 0)?;
                    Some(format!("{} · {quant}", fit(model, space)))
                })
                .unwrap_or_else(|| fit(name, w));
            line(f, inner, 0, short.fg(BLUE));
        }
        for (i, (text, color)) in body
            .into_iter()
            .skip(self.offset + pinned)
            .take(available - pinned)
            .enumerate()
        {
            line(f, inner, (i + pinned) as u16, text.fg(color));
        }
        if limit > 0 {
            let label = tr!(scroll, self.offset + 1, limit + 1);
            line(f, inner, available as u16, fit(&label, w).fg(DIM));
        }
        // A warning must not scroll away or be bypassed via End.
        if warn {
            line(
                f,
                inner,
                available as u16 + 1,
                tr!(irreversible).fg(RED).bold(),
            );
        }
        let y = inner.y + available as u16 + 1 + u16::from(warn);
        let button = |width: usize, index: u16, indent: usize| {
            let x = if stacked {
                (w - width) / 2
            } else {
                (w - total) / 2 + indent
            };
            Rect::new(
                inner.x + 1 + x as u16,
                y + if stacked { index } else { 0 },
                width as u16,
                1,
            )
        };
        let buttons = Buttons {
            cancel: button(left, 0, 0),
            action: button(right, 1, left + 2),
            delete: extra
                .filter(|_| last)
                .map(|width| button(width, 2, left + right + 4)),
            page,
            last,
        };
        let action = if last { primary } else { tr!(trash_more) };
        for (rect, label, choice, color) in [
            (
                Some(buttons.cancel),
                tr!(trash_cancel),
                Choice::Cancel,
                MINT,
            ),
            (
                Some(buttons.action),
                action,
                Choice::Primary,
                if last { accent } else { BLUE },
            ),
            (buttons.delete, tr!(delete_option), Choice::Delete, RED),
        ] {
            let Some(r) = rect else { continue };
            let pad = r.width as usize - cells(label) - 4;
            let text = format!(
                "{}{}{}",
                " ".repeat(pad / 2),
                label,
                " ".repeat(pad - pad / 2)
            );
            let label = if self.selected == choice {
                format!("› {text} ‹").fg(BG).bg(color).bold()
            } else {
                format!("[ {text} ]").fg(color).bg(PICK)
            };
            line(f, r, 0, label);
        }
        for (i, hint) in hints.into_iter().enumerate() {
            let row = y - inner.y + button_rows as u16 + i as u16;
            line(f, inner, row, Line::from(hint).centered().fg(DIM));
        }
        Some(buttons)
    }

    fn scroll(&mut self, offset: usize) {
        self.offset = offset;
        self.selected = Choice::Cancel;
        self.pressed = None;
    }

    fn activate(&mut self, action: Choice, b: Buttons) -> Option<Choice> {
        if action == Choice::Primary && !b.last {
            self.scroll(self.offset.saturating_add(b.page));
            None
        } else if action == Choice::Delete && b.delete.is_none() {
            self.scroll(self.offset);
            None
        } else {
            Some(action)
        }
    }

    fn handle(&mut self, event: Event, buttons: Option<Buttons>) -> Option<Choice> {
        let pressed = self.pressed.take();
        match event {
            Event::Resize(..) | Event::Paste(_) => self.scroll(self.offset),
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                if matches!(k.code, K::Esc | K::Char('q'))
                    || k.modifiers.contains(KeyModifiers::CONTROL)
                        && matches!(k.code, K::Char('c' | 'd'))
                {
                    return Some(Choice::Cancel);
                }
                let b = buttons?;
                match k.code {
                    K::Left | K::BackTab => {
                        self.selected = match self.selected {
                            Choice::Delete => Choice::Primary,
                            Choice::Cancel if k.code == K::BackTab => {
                                if b.delete.is_some() {
                                    Choice::Delete
                                } else {
                                    Choice::Primary
                                }
                            }
                            _ => Choice::Cancel,
                        }
                    }
                    K::Right | K::Tab => {
                        self.selected = match self.selected {
                            Choice::Cancel => Choice::Primary,
                            Choice::Primary if b.delete.is_some() => Choice::Delete,
                            _ if k.code == K::Tab => Choice::Cancel,
                            _ => self.selected,
                        }
                    }
                    K::Up => self.scroll(self.offset.saturating_sub(1)),
                    K::Down => self.scroll(self.offset.saturating_add(1)),
                    K::PageUp => self.scroll(self.offset.saturating_sub(b.page)),
                    K::PageDown => self.scroll(self.offset.saturating_add(b.page)),
                    K::Home => self.scroll(0),
                    K::End => self.scroll(usize::MAX),
                    K::Enter if k.kind == KeyEventKind::Press => {
                        return self.activate(self.selected, b)
                    }
                    K::Char(_) => self.selected = Choice::Cancel,
                    _ => {}
                }
            }
            Event::Mouse(m) => {
                let b = buttons?;
                let hit = b.hit(m.column, m.row);
                match m.kind {
                    MouseEventKind::Down(MouseButton::Left) => self.pressed = hit,
                    MouseEventKind::Up(MouseButton::Left) if hit == pressed => {
                        return self.activate(hit?, b);
                    }
                    MouseEventKind::ScrollUp => self.scroll(self.offset.saturating_sub(2)),
                    MouseEventKind::ScrollDown => self.scroll(self.offset.saturating_add(2)),
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use event::{KeyEvent, MouseEvent};
    use ratatui::backend::TestBackend;

    fn key(code: K) -> Event {
        Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn mouse(kind: MouseEventKind, rect: Rect) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column: rect.x,
            row: rect.y,
            modifiers: KeyModifiers::NONE,
        })
    }

    fn draw(d: &mut Dialog, w: u16, h: u16, paths: &[&str]) -> Option<Buttons> {
        let mut review = Review::new(Step::Choose, "demo");
        for path in paths {
            review.detail(*path);
        }
        render(d, w, h, &review)
    }

    fn render(d: &mut Dialog, w: u16, h: u16, review: &Review) -> Option<Buttons> {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut controls = None;
        let frame = t.draw(|f| controls = d.draw(f, review)).unwrap();
        if let Some(b) = controls {
            assert!(b.page > 0);
            let screen = frame
                .buffer
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>();
            let normalized = |s: &str| s.split_whitespace().collect::<String>();
            let printed = normalized(&screen);
            let (title, _) = review.step.labels();
            assert!(
                printed.contains(&normalized(title)),
                "{} {w}x{h}: {screen}",
                i18n::code()
            );
            if review.step == Step::Erase {
                assert!(
                    printed.contains(&normalized(tr!(irreversible))),
                    "{} {w}x{h}: {screen}",
                    i18n::code()
                );
            }
            if review.step == Step::Choose && b.last {
                assert!(printed.contains(&normalized(tr!(delete_option))));
                assert!(b.delete.is_some());
            } else {
                assert!(b.delete.is_none());
            }
            let label = if b.last {
                review.step.labels().1
            } else {
                tr!(trash_more)
            };
            for text in [tr!(trash_cancel), label, "Tab", "Enter", "Esc"] {
                assert!(
                    printed.contains(&normalized(text)),
                    "{} {w}x{h} missing {text} {screen}",
                    i18n::code()
                );
            }
            for (rect, target) in [(b.action, Choice::Primary), (b.cancel, Choice::Cancel)] {
                assert_eq!(b.hit(rect.x, rect.y), Some(target));
                assert_eq!(b.hit(rect.x + rect.width - 1, rect.y), Some(target));
                assert_ne!(b.hit(rect.x + rect.width, rect.y), Some(target));
            }
        }
        controls
    }

    #[test]
    fn layout_and_paging_in_every_language() {
        let name = format!("/home/demo/モデル/{}/folder with spaces", "長".repeat(85));
        let paths = [name.as_str(), "/home/demo/models/last"];
        for &(lang, _) in i18n::LANGUAGES {
            i18n::select(lang).unwrap();
            for (w, h) in super::super::tests::screen_sizes() {
                let mut d = Dialog::default();
                if w < 32 || h < 10 {
                    assert!(draw(&mut d, w, h, &paths).is_none());
                    continue;
                }
                let b = draw(&mut d, w, h, &paths).unwrap();
                let end = if b.last {
                    b
                } else {
                    d.handle(key(K::Right), Some(b));
                    assert_eq!(d.handle(key(K::Enter), Some(b)), None);
                    assert_eq!(d.selected, Choice::Cancel);
                    assert_eq!(d.offset, b.page);
                    d.handle(key(K::End), Some(b));
                    draw(&mut d, w, h, &paths).unwrap()
                };
                assert!(end.last);
                assert!(end.delete.is_some());
                let mut other = Dialog::default();
                other.handle(key(K::Tab), Some(end));
                other.handle(key(K::Tab), Some(end));
                assert_eq!(other.handle(key(K::Enter), Some(end)), Some(Choice::Delete));
                assert_eq!(d.handle(key(K::Enter), Some(end)), Some(Choice::Cancel));
                assert_eq!(d.handle(key(K::Tab), Some(end)), None);
                assert_eq!(d.handle(key(K::Enter), Some(end)), Some(Choice::Primary));
            }
        }
    }

    #[test]
    fn all_confirmations_start_on_cancel_and_fit() {
        for &(lang, _) in i18n::LANGUAGES {
            i18n::select(lang).unwrap();
            for step in [Step::Erase, Step::Unload, Step::Undo, Step::Reload] {
                let mut review = Review::new(step, "demo · Q8_0");
                review.detail("/root/models/owner/demo");
                for (w, h) in super::super::tests::screen_sizes() {
                    let mut dialog = Dialog::default();
                    let Some(b) = render(&mut dialog, w, h, &review) else {
                        assert!(w < 32 || h < 10);
                        continue;
                    };
                    assert_eq!(dialog.handle(key(K::Enter), Some(b)), Some(Choice::Cancel));
                    if step == Step::Erase {
                        dialog.handle(key(K::Tab), Some(b));
                        dialog.handle(Event::Paste("enter".into()), Some(b));
                        assert_eq!(dialog.handle(key(K::Enter), Some(b)), Some(Choice::Cancel));
                    }
                }
            }
        }
    }
    #[test]
    fn never_moves_on_default_paste_or_resize() {
        let mut d = Dialog::default();
        let b = draw(&mut d, 80, 24, &["/example"]).unwrap();
        assert!(b.last);
        for sequence in [
            vec![key(K::Enter)],
            vec![key(K::Right), key(K::Esc)],
            vec![key(K::Right), key(K::Left), key(K::Enter)],
            vec![key(K::Right), Event::Resize(50, 10), key(K::Enter)],
            vec![key(K::Right), Event::Paste("\t\r".into()), key(K::Enter)],
            vec![key(K::Right), key(K::Char('t')), key(K::Enter)],
        ] {
            let mut d = Dialog::default();
            assert_eq!(
                sequence.into_iter().find_map(|e| d.handle(e, Some(b))),
                Some(Choice::Cancel)
            );
        }
        d.handle(key(K::Right), Some(b));
        assert_eq!(d.handle(key(K::Enter), None), None);
        assert_eq!(d.handle(key(K::Esc), None), Some(Choice::Cancel));
    }

    #[test]
    fn click_requires_press_and_release_on_same_button() {
        let mut d = Dialog::default();
        let b = draw(&mut d, 32, 10, &["/example"]).unwrap();
        let down = MouseEventKind::Down(MouseButton::Left);
        let up = MouseEventKind::Up(MouseButton::Left);
        assert_eq!(d.handle(mouse(up, b.action), Some(b)), None);
        d.handle(mouse(down, b.cancel), Some(b));
        assert_eq!(d.handle(mouse(up, b.action), Some(b)), None);
        d.handle(mouse(down, b.action), Some(b));
        d.handle(Event::Resize(60, 13), Some(b));
        assert_eq!(d.handle(mouse(up, b.action), Some(b)), None);
        for (button, confirm) in [
            (b.cancel, Choice::Cancel),
            (b.action, Choice::Primary),
            (b.delete.unwrap(), Choice::Delete),
        ] {
            assert_eq!(d.handle(mouse(down, button), Some(b)), None);
            assert_eq!(d.handle(mouse(up, button), Some(b)), Some(confirm));
        }
    }
}
