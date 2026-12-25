#![cfg_attr(not(windows), allow(dead_code))]
mod daily;
mod engine;
mod events;
mod fault;
mod json;
#[cfg(windows)]
mod pipe;
mod policy;
#[cfg(windows)]
mod power;
#[cfg(windows)]
mod probe;
mod protocol;
#[cfg(any(test, windows))]
mod report;
mod sensors;
#[cfg(windows)]
mod server;
#[cfg(windows)]
mod service;
mod storage;
#[cfg(windows)]
mod telemetry;
#[cfg(windows)]
mod win;
#[cfg(windows)]
mod wmi;

#[derive(PartialEq, Debug)]
enum Action {
    Service,
    Probe,
    Switch,
    Once,
    Private(String),
}
fn config(args: impl IntoIterator<Item = String>) -> Result<Action, &'static str> {
    let mut args = args.into_iter();
    let Some(arg) = args.next() else {
        return Ok(Action::Probe);
    };
    if args.next().is_some() {
        return Err("Only one operation is permitted");
    }
    match arg.as_str() {
        "service" => Ok(Action::Service),
        "--once" => Ok(Action::Once),
        "--switch-test" => Ok(Action::Switch),
        _ => {
            let name = arg
                .strip_prefix("--pipe=")
                .ok_or("Expected service, --once, --switch-test or --pipe=NAME")?;
            if name.is_empty()
                || name.len() > 200
                || name.starts_with('.')
                || name.ends_with('.')
                || name.eq_ignore_ascii_case(protocol::PRODUCTION)
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                return Err("Unsafe or reserved pipe name");
            }
            Ok(Action::Private(name.to_owned()))
        }
    }
}
#[cfg(not(windows))]
fn main() {
    eprintln!("MechrevoCheck runs on Windows x64 only.");
}
#[cfg(windows)]
fn main() -> std::io::Result<()> {
    let action = config(std::env::args().skip(1)).map_err(std::io::Error::other)?;
    match action {
        Action::Service => service::dispatch(),
        Action::Probe => probe::run(false),
        Action::Switch => probe::run(true),
        Action::Once => server::once(),
        Action::Private(name) => server::private(name),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_cli() {
        assert_eq!(config([]), Ok(Action::Probe));
        for (text, action) in [
            ("service", Action::Service),
            ("--once", Action::Once),
            ("--switch-test", Action::Switch),
            ("--pipe=Lab.1_2", Action::Private("Lab.1_2".into())),
        ] {
            assert_eq!(config([text.into()]), Ok(action));
        }
        for arg in [
            "--pipe=MECHREVO.Control.V1",
            "--pipe=Mechrevo.Control.v1.",
            "--pipe=",
            r"--pipe=\\.\pipe\Mechrevo.Control.v1",
            "--pipe=.",
            "--pipe=a/b",
            "--allow-non-interactive",
            "--pipe=.foo",
            "--pipe=foo ",
            "--service",
        ] {
            assert!(config([arg.into()]).is_err());
        }
        assert!(config(["service".into(), "--pipe=lab".into()]).is_err());
    }
}
