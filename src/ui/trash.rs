//! A separate confirmation for moving model folders to the desktop Trash.
use super::*;
use event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    MouseButton, MouseEventKind,
};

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
    page: usize,
    last: bool,
}
impl Buttons {
    fn hit(self, x: u16, y: u16) -> Option<bool> {
        [(self.cancel, false), (self.action, true)]
            .into_iter()
            .find(|(r, _)| r.y == y && (r.x..r.x + r.width).contains(&x))
            .map(|(_, action)| action)
    }
}

#[derive(Default)]
struct Dialog {
    offset: usize,
    action: bool,
    pressed: Option<bool>,
}

impl Dialog {
    fn draw(&mut self, f: &mut Frame, paths: &[&str]) -> Option<Buttons> {
        if too_small(f) {
            return None;
        }
        let w = f.area().width.min(88) as usize - 4;
        let mut body = vec![tr!(trash_confirm, paths.len())];
        for path in paths {
            body.extend(wrap_cells(path, w));
        }
        let mut hints = vec!["← → / Tab".to_string()];
        hints.extend(tr!(enter_code).split("  ").map(str::to_owned));
        let hints = pack(&hints, w);
        let left = cells(tr!(trash_cancel)) + 4;
        // Keep pagination stable when the Next button becomes Move to Trash.
        let right = cells(tr!(trash)).max(cells(tr!(trash_more))) + 4;
        let stacked = left + right + 2 > w;
        let footer = hints.len() + 2 + usize::from(stacked);
        let panel_area = center(
            f.area(),
            88,
            (body.len() + footer + 2).min(u16::MAX as usize) as u16,
        );
        let block = panel(tr!(trash), GOLD);
        let inner = block.inner(panel_area);
        f.render_widget(block, panel_area);
        let page = inner.height as usize - footer;
        let limit = body.len().saturating_sub(page);
        self.offset = self.offset.min(limit);
        let last = self.offset == limit;
        for (i, text) in body.into_iter().skip(self.offset).take(page).enumerate() {
            let color = if self.offset + i == 0 { BLUE } else { TEXT };
            line(f, inner, i as u16, text.fg(color));
        }
        if limit > 0 {
            let label = tr!(scroll, self.offset + 1, limit + 1);
            line(f, inner, page as u16, fit(&label, w).fg(DIM));
        }
        let y = inner.y + page as u16 + 1;
        let button = |width: usize, second: bool| {
            let x = if stacked {
                (w - width) / 2
            } else {
                (w - left - right - 2) / 2 + if second { left + 2 } else { 0 }
            };
            Rect::new(
                inner.x + 1 + x as u16,
                y + u16::from(stacked && second),
                width as u16,
                1,
            )
        };
        let buttons = Buttons {
            cancel: button(left, false),
            action: button(right, true),
            page,
            last,
        };
        let action = if last { tr!(trash) } else { tr!(trash_more) };
        for (r, label, selected, color) in [
            (buttons.cancel, tr!(trash_cancel), !self.action, MINT),
            (
                buttons.action,
                action,
                self.action,
                if last { GOLD } else { BLUE },
            ),
        ] {
            let pad = r.width as usize - cells(label) - 4;
            let text = format!(
                "{}{}{}",
                " ".repeat(pad / 2),
                label,
                " ".repeat(pad - pad / 2)
            );
            let label = if selected {
                format!("› {text} ‹").fg(BG).bg(color).bold()
            } else {
                format!("[ {text} ]").fg(color).bg(PICK)
            };
            line(f, r, 0, label);
        }
        for (i, hint) in hints.into_iter().enumerate() {
            let row = buttons.action.y - inner.y + 1 + i as u16;
            line(f, inner, row, Line::from(hint).centered().fg(DIM));
        }
        Some(buttons)
    }

    fn scroll(&mut self, offset: usize) {
        self.offset = offset;
        self.action = false;
        self.pressed = None;
    }

    fn activate(&mut self, action: bool, b: Buttons) -> Option<bool> {
        if action && !b.last {
            self.scroll(self.offset.saturating_add(b.page));
            None
        } else {
            Some(action)
        }
    }

    fn handle(&mut self, event: Event, buttons: Option<Buttons>) -> Option<bool> {
        let pressed = self.pressed.take();
        match event {
            Event::Resize(..) | Event::Paste(_) => self.scroll(self.offset),
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                if matches!(k.code, K::Esc | K::Char('q'))
                    || k.modifiers.contains(KeyModifiers::CONTROL)
                        && matches!(k.code, K::Char('c' | 'd'))
                {
                    return Some(false);
                }
                let b = buttons?;
                match k.code {
                    K::Left => self.action = false,
                    K::Right => self.action = true,
                    K::Tab | K::BackTab => self.action = !self.action,
                    K::Up => self.scroll(self.offset.saturating_sub(1)),
                    K::Down => self.scroll(self.offset.saturating_add(1)),
                    K::PageUp => self.scroll(self.offset.saturating_sub(b.page)),
                    K::PageDown => self.scroll(self.offset.saturating_add(b.page)),
                    K::Home => self.scroll(0),
                    K::End => self.scroll(usize::MAX),
                    K::Enter if k.kind == KeyEventKind::Press => {
                        return self.activate(self.action, b)
                    }
                    K::Char(_) => self.action = false,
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

pub(crate) fn confirm(t: &mut Screen, paths: &[&str]) -> Result<bool> {
    let mut dialog = Dialog::default();
    loop {
        let capture = Capture;
        execute!(io::stdout(), EnableBracketedPaste, EnableMouseCapture)?;
        loop {
            let mut buttons = None;
            let area = t.draw(|f| buttons = dialog.draw(f, paths))?.area;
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
            if let Some(yes) = dialog.handle(event, buttons) {
                return Ok(yes);
            }
        }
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
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut controls = None;
        let frame = t.draw(|f| controls = d.draw(f, paths)).unwrap();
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
            let label = if b.last { tr!(trash) } else { tr!(trash_more) };
            for text in [tr!(trash_cancel), label, "Tab", "Enter", "Esc"] {
                assert!(
                    printed.contains(&normalized(text)),
                    "{} {w}x{h} missing {text} {screen}",
                    i18n::code()
                );
            }
            for (rect, target) in [(b.action, true), (b.cancel, false)] {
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
                    assert!(!d.action);
                    assert_eq!(d.offset, b.page);
                    d.handle(key(K::End), Some(b));
                    draw(&mut d, w, h, &paths).unwrap()
                };
                assert!(end.last);
                assert_eq!(d.handle(key(K::Enter), Some(end)), Some(false));
                assert_eq!(d.handle(key(K::Tab), Some(end)), None);
                assert_eq!(d.handle(key(K::Enter), Some(end)), Some(true));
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
                Some(false)
            );
        }
        d.handle(key(K::Right), Some(b));
        assert_eq!(d.handle(key(K::Enter), None), None);
        assert_eq!(d.handle(key(K::Esc), None), Some(false));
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
        for (button, confirm) in [(b.cancel, false), (b.action, true)] {
            assert_eq!(d.handle(mouse(down, button), Some(b)), None);
            assert_eq!(d.handle(mouse(up, button), Some(b)), Some(confirm));
        }
    }
}
