//! Keep lms attached to a real terminal for interactive variant selection.
//! The outer terminal stays in lmsdeck's raw/alternate-screen session.
use super::*;
use std::{
    fs::File,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::{CommandExt, ExitStatusExt},
    },
};
use stream::{Decoder, Output};

fn dimensions(size: (u16, u16)) -> libc::winsize {
    libc::winsize {
        ws_col: size.0,
        ws_row: size.1,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

fn checked(ret: libc::c_int) -> io::Result<()> {
    if ret < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn open(size: (u16, u16)) -> io::Result<(File, File)> {
    let (mut master, mut slave) = (-1, -1);
    let mut ws = dimensions(size);
    // SAFETY: openpty initializes two distinct owned descriptors on success.
    let (master, slave) = unsafe {
        checked(libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            // BSD declares a mutable pointer, Linux accepts a const pointer.
            &raw mut ws,
        ))?;
        (File::from_raw_fd(master), File::from_raw_fd(slave))
    };
    // SAFETY: both descriptors stay open while these flags are set.
    unsafe {
        checked(libc::fcntl(
            master.as_raw_fd(),
            libc::F_SETFD,
            libc::FD_CLOEXEC,
        ))?;
        checked(libc::fcntl(
            slave.as_raw_fd(),
            libc::F_SETFD,
            libc::FD_CLOEXEC,
        ))?;
        checked(libc::fcntl(
            master.as_raw_fd(),
            libc::F_SETFL,
            libc::O_NONBLOCK,
        ))?;
    }
    Ok((master, slave))
}

fn spawn(mut cmd: Command, slave: File) -> io::Result<Running> {
    cmd.stdin(slave.try_clone()?)
        .stdout(slave.try_clone()?)
        .stderr(slave);
    // SAFETY: only async-signal-safe operations in the child before exec.
    // Use the new slave as the controlling terminal for Ctrl+C and SIGWINCH.
    unsafe {
        cmd.pre_exec(|| {
            checked(libc::setsid())?;
            checked(libc::ioctl(libc::STDIN_FILENO, libc::TIOCSCTTY as _, 0))
        });
    }
    Ok(Running(cmd.spawn()?))
}

fn picker(t: &mut Screen) -> io::Result<()> {
    t.clear()?;
    execute!(
        io::stdout(),
        crossterm::cursor::MoveTo(0, 0),
        crossterm::style::ResetColor
    )?;
    t.show_cursor()
}

struct Display<'a> {
    name: &'a str,
    current: Option<Progress>,
}

impl Display<'_> {
    fn redraw(&self, t: &mut Screen) -> io::Result<()> {
        if let Some(p) = &self.current {
            t.draw(|f| p.draw(f, self.name))?;
        }
        Ok(())
    }
    fn emit(&mut self, t: &mut Screen, event: Output) -> io::Result<()> {
        match event {
            Output::Pass(bytes) => {
                if self.current.take().is_some() {
                    picker(t)?;
                }
                let mut stdout = io::stdout().lock();
                stdout.write_all(bytes)?;
                stdout.flush()
            }
            Output::Draw(p) => {
                if self.current.as_ref() == Some(&p) {
                    return Ok(());
                }
                if self.current.is_none() {
                    t.clear()?;
                }
                self.current = Some(p);
                self.redraw(t)
            }
        }
    }
}

fn pause(t: &mut Screen, child: &Child) -> Result<()> {
    // Only signal the private process group created by setsid above.
    let group = -(child.id() as libc::pid_t);
    // SAFETY: kill only accepts integer process and signal IDs.
    unsafe {
        checked(libc::kill(group, libc::SIGSTOP))?;
    }
    let result = with_shell(t, suspend);
    // SAFETY: the child is still owned, its PID cannot have been reused.
    unsafe {
        checked(libc::kill(group, libc::SIGCONT))?;
    }
    result
}

fn interact(t: &mut Screen, cmd: Command, name: &str) -> Result<()> {
    let mut size = terminal::size()?;
    let Ok((mut master, slave)) = open(size) else {
        return native(t, cmd);
    };
    let mut child = spawn(cmd, slave)?;
    let mut canceled = false;
    let fd = master.as_raw_fd();
    let mut display = Display {
        name,
        current: None,
    };
    let mut decoder = Decoder::default();
    let mut last = Instant::now();
    let mut input = Vec::new();
    let mut buf = [0; 8192];
    picker(t)?;
    loop {
        let now = terminal::size()?;
        if size != now {
            let ws = dimensions(now);
            // SAFETY: fd is the live PTY master; ws is initialized and valid.
            unsafe {
                checked(libc::ioctl(fd, libc::TIOCSWINSZ as _, &ws))?;
            }
            size = now;
            display.redraw(t)?;
        }
        // Do not read ahead of the child while it is back-pressured. A large
        // paste must not block the output needed for the next prompt.
        let (host, pty) = if input.is_empty() {
            (libc::POLLIN, libc::POLLIN)
        } else {
            (0, libc::POLLIN | libc::POLLOUT)
        };
        let mut fds = [
            libc::pollfd {
                fd: libc::STDIN_FILENO,
                events: host,
                revents: 0,
            },
            libc::pollfd {
                fd,
                events: pty,
                revents: 0,
            },
        ];
        // SAFETY: fds names two initialized poll descriptors.
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, 80) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err.into());
        }
        // A background helper inheriting the slave must not keep the
        // dashboard locked after lms exits and all queued output is drained.
        if rc == 0 && child.0.try_wait()?.is_some() {
            break;
        }
        if fds[1].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            match master.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    decoder.feed(&buf[..n], false, |e| display.emit(t, e))?;
                    last = Instant::now();
                }
                Err(e) if e.raw_os_error() == Some(libc::EIO) => break, // Linux PTY closed
                Err(e) if transient(&e) => (),
                Err(e) => return Err(e.into()),
            }
        } else if last.elapsed() >= Duration::from_millis(180) {
            decoder.feed(&[], true, |e| display.emit(t, e))?;
            last = Instant::now();
        }
        if fds[0].revents & (libc::POLLERR | libc::POLLHUP) != 0 {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe).into());
        }
        if fds[0].revents & libc::POLLIN != 0 {
            // SAFETY: read at most the allocated byte count from the real terminal.
            let n = unsafe { libc::read(libc::STDIN_FILENO, buf.as_mut_ptr().cast(), buf.len()) };
            if n < 0 {
                let err = io::Error::last_os_error();
                if transient(&err) {
                    continue;
                }
                return Err(err.into());
            }
            if n == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
            if buf[..n as usize] == [0x1a] {
                pause(t, &child.0)?;
                display.redraw(t)?;
            } else {
                canceled = matches!(&buf[..n as usize], b"\x03" | b"\x1b");
                input.extend_from_slice(&buf[..n as usize]);
            }
        }
        if fds[1].revents & libc::POLLOUT != 0 {
            match master.write(&input) {
                Ok(n) => {
                    input.drain(..n);
                }
                Err(e) if transient(&e) => (),
                Err(e) => return Err(e.into()),
            }
        }
    }
    decoder.feed(&[], true, |e| display.emit(t, e))?;
    let status = child.0.wait()?;
    finish(status, canceled || status.signal() == Some(libc::SIGINT))
}

fn transient(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

pub(in crate::ui) fn select(t: &mut Screen, cmd: Command, name: &str) -> Result<()> {
    let result = interact(t, cmd, name);
    execute!(
        io::stdout(),
        crossterm::style::ResetColor,
        terminal::EnableLineWrap
    )?;
    t.hide_cursor()?;
    t.clear()?;
    result
}
