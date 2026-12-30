//! lms brackets a spinner update with ANSI save/restore-cursor sequences.
//! Reads from a PTY can split any part of the frame, including a UTF-8 glyph.
//! All other output, especially interactive prompts, passes through unchanged.
use super::*;

const SAVE: &[u8] = b"\x1b[s";
const HIDE_SAVE: &[u8] = b"\x1b[?25l\x1b[s";
const RESTORE: &[u8] = b"\x1b[u";
const LIMIT: usize = 4096;

fn progress(frame: &[u8]) -> Option<Progress> {
    let text = estimate::plain(std::str::from_utf8(frame).ok()?);
    let (bar, tail) = text.split_once(']')?;
    if text.contains('\n') || !bar.contains('[') {
        return None;
    }
    let (percent, info) = tail.split_once('%')?;
    let percent = percent.trim().parse::<f64>().ok()?;
    if !(0.0..=100.0).contains(&percent) {
        return None;
    }
    let mut out = Progress {
        percent,
        ..Progress::default()
    };
    if !info.trim().is_empty() {
        let mut fields = info.trim().strip_prefix('|')?.split('|').map(str::trim);
        let amount = fields.next()?;
        let speed = fields.next()?;
        let eta = fields.next()?.strip_prefix("ETA")?.trim();
        if fields.next().is_some() || !amount.contains('/') || !speed.ends_with("/s") {
            return None;
        }
        out.amount = amount.split_whitespace().collect::<Vec<_>>().join(" ");
        out.speed = speed.into();
        out.eta = eta.into();
    }
    Some(out)
}

#[derive(Default)]
pub(super) struct Decoder {
    pending: Vec<u8>,
}

pub(super) enum Output<'a> {
    Pass(&'a [u8]),
    Draw(Progress),
}

impl Decoder {
    // Flush incomplete or unrecognized control sequences on a short idle
    // timeout so a prompt that saves the cursor can never wait on this parser.
    pub(super) fn feed(
        &mut self,
        bytes: &[u8],
        flush: bool,
        mut emit: impl FnMut(Output) -> io::Result<()>,
    ) -> io::Result<()> {
        self.pending.extend_from_slice(bytes);
        let buf = &self.pending;
        let (mut start, mut at) = (0, 0);
        while at < buf.len() {
            let chunk = &buf[at..];
            if chunk[0] != 0x1b {
                at += 1;
                continue;
            }
            let markers = [HIDE_SAVE, SAVE];
            let Some(marker) = markers.iter().find(|m| chunk.starts_with(m)) else {
                if !flush && markers.iter().any(|m| m.starts_with(chunk)) {
                    break;
                }
                at += 1;
                continue;
            };
            let body = &chunk[marker.len()..chunk.len().min(LIMIT)];
            let Some(end) = body.windows(RESTORE.len()).position(|x| x == RESTORE) else {
                if !flush && chunk.len() < LIMIT {
                    break;
                }
                at += marker.len();
                continue;
            };
            let next = at + marker.len() + end + RESTORE.len();
            if let Some(p) = progress(&body[..end]) {
                if start < at {
                    emit(Output::Pass(&buf[start..at]))?;
                }
                emit(Output::Draw(p))?;
                start = next;
            }
            at = next;
        }
        if start < at {
            emit(Output::Pass(&buf[start..at]))?;
        }
        self.pending.drain(..at);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(chunks: &[&[u8]]) -> (Vec<u8>, Vec<Progress>) {
        let mut raw = Vec::new();
        let mut updates = Vec::new();
        let mut decoder = Decoder::default();
        let mut collect = |output: Output| {
            match output {
                Output::Pass(bytes) => raw.extend_from_slice(bytes),
                Output::Draw(p) => updates.push(p),
            }
            Ok(())
        };
        for chunk in chunks {
            decoder.feed(chunk, false, &mut collect).unwrap();
        }
        decoder.feed(&[], true, collect).unwrap();
        (raw, updates)
    }

    #[test]
    fn progress_can_split_at_any_byte() {
        let choice = b"\x1b[?25lSelect: Q4 / Q8\x1b[0m\r\n";
        let frame="\x1b[?25l\x1b[s\x1b[0K\r⠙ [███▏                   ] 14.24% |   2.47 GB / 17.35 GB | 64.02 MB/s | ETA 03:52          \x1b[u".as_bytes();
        let followup = b"\x1b[?25h\r\nPress Enter";
        let all = [choice.as_slice(), frame, frame, followup].concat();
        let expected = Progress {
            percent: 14.24,
            amount: "2.47 GB / 17.35 GB".into(),
            speed: "64.02 MB/s".into(),
            eta: "03:52".into(),
        };
        let check = |parts: &[&[u8]]| {
            let (raw, updates) = decoded(parts);
            assert_eq!(raw, [choice.as_slice(), followup].concat());
            assert_eq!(updates.len(), 2);
            assert!(updates.iter().all(|p| p == &expected));
        };
        for split in 0..=all.len() {
            check(&[&all[..split], &all[split..]]);
        }
        check(&all.chunks(1).collect::<Vec<_>>());
    }

    #[test]
    fn incomplete_unknown_and_oversized_sequences_pass_through() {
        let raw=format!("\x1b[sChoose a file [1] 2% discount?\x1b[u\x1b[s[--] NaN%\x1b[u\x1b[s[ ] 123%\x1b[u\x1b[s{}\x1b[u\x1b[sType here", "x".repeat(LIMIT+50));
        let (output, updates) = decoded(&raw.as_bytes().chunks(37).collect::<Vec<_>>());
        assert_eq!(raw.as_bytes(), output);
        assert!(updates.is_empty());
        assert_eq!(progress(b"\r[   ] 0.00%").unwrap().percent, 0.);
        assert_eq!(progress(b"\r[===] 100.00%").unwrap().percent, 100.);
    }
}
