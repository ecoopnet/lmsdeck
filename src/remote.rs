use super::*;
#[cfg(unix)]
use std::os::unix::process::CommandExt;

fn valid_host(target: &str) -> bool {
    let valid = |s: &str| {
        !s.is_empty()
            && !s.starts_with('-')
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    };
    let (user, host) = target.split_once('@').unwrap_or(("default", target));
    valid(user) && (valid(host) || host.parse::<std::net::Ipv6Addr>().is_ok())
}

fn command(args: &[String]) -> Result<Command> {
    let (host, tail) = args.split_first().ok_or(tr!(missing_host))?;
    if !valid_host(host) {
        return Err(tr!(invalid_host).into());
    }
    // SSH invokes a login shell. Only fixed strings may enter the remote command.
    let flag = match tail {
        [] => "",
        [s] => match s.as_str() {
            "--list" | "-l" => " --list",
            "--disk" => " --disk",
            "--doctor" => " --doctor",
            "--who" => " --who",
            "--version" | "-V" => " --version",
            _ => return Err(i18n::help().into()),
        },
        _ => return Err(i18n::help().into()),
    };
    let language = i18n::code();
    let missing = tr!(missing_remote);
    // A POSIX single-quoted argument, including translations containing quotes.
    let quoted = |s: &str| format!("'{}'", s.replace(char::from(39), "'\\''"));
    let script = format!(
        r#"export LMSDECK_LANG={language}
unset LMSDECK_API LMSDECK_API_TOKEN
export LMSDECK_REMOTE="$(hostname -s 2>/dev/null || echo remote)"
export PATH="$PATH:$HOME/.local/bin:$HOME/.cargo/bin:$HOME/.bun/bin:/opt/homebrew/bin:/usr/local/bin"
command -v lmsdeck >/dev/null || {{ echo {} >&2; exit 127; }}
exec lmsdeck{flag}"#,
        quoted(missing)
    );
    let mut ssh = Command::new("ssh");
    ssh.env_remove("LMSDECK_API_TOKEN").args([
        if flag.is_empty() { "-t" } else { "-T" },
        "--",
        host,
        &format!("sh -c {}", quoted(&script)),
    ]);
    Ok(ssh)
}

pub fn run(args: &[String]) -> Result<()> {
    let mut ssh = command(args)?;
    if args.len() == 1 && (!io::stdin().is_terminal() || !io::stdout().is_terminal()) {
        return Err(tr!(tty).into());
    }
    #[cfg(unix)]
    {
        Err(ssh.exec().into())
    }
    #[cfg(not(unix))]
    {
        std::process::exit(ssh.status()?.code().unwrap_or(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_remote_args() {
        for h in [
            "-V",
            "me@-o",
            "@",
            "bad name",
            "a;b",
            "a@b@c",
            "$(foo)",
            "-oProxyCommand=x",
        ] {
            assert!(!valid_host(h))
        }
        for h in ["my-studio", "user@10.0.0.1", "user@::1"] {
            assert!(valid_host(h))
        }
        assert!(command(&["host".into(), "--who; id".into()]).is_err());
        assert!(command(&["host".into(), "--who".into(), "extra".into()]).is_err());
        for (args, pty) in [
            (vec!["host".into()], "-t"),
            (vec!["host".into(), "--disk".into()], "-T"),
        ] {
            let cmd = command(&args).unwrap();
            assert_eq!(cmd.get_args().next().unwrap(), pty);
        }
    }
}
