mod json;
mod pipe;
mod protocol;
mod server;
mod telemetry;
mod win;
mod wmi;

use std::io::{self, Write};
use std::time::Duration;

const DEFAULT_PIPE: &str = "Mechrevo.Control.RustProto.v1";
struct Config {
    pipe: String,
    once: bool,
    allow_non_interactive: bool,
    interval: Duration,
}
fn config(args: impl Iterator<Item = String>) -> Result<Config, &'static str> {
    let mut cfg = Config {
        pipe: DEFAULT_PIPE.into(),
        once: false,
        allow_non_interactive: false,
        interval: Duration::from_secs(1),
    };
    for arg in args {
        if arg == "--once" {
            cfg.once = true;
        } else if arg == "--allow-non-interactive" {
            cfg.allow_non_interactive = true;
        } else if let Some(name) = arg.strip_prefix("--pipe=") {
            if name.is_empty()
                || name.len() > 240
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                || name
                    .trim_end_matches('.')
                    .eq_ignore_ascii_case("Mechrevo.Control.v1")
            {
                return Err("Unsafe or invalid pipe name");
            }
            cfg.pipe = name.to_owned();
        } else if let Some(ms) = arg.strip_prefix("--interval-ms=") {
            let n = ms
                .parse::<u32>()
                .ok()
                .filter(|v| (1000..=60000).contains(v))
                .ok_or("Expected --interval-ms in 1000..=60000")?;
            cfg.interval = Duration::from_millis(n as u64);
        } else {
            return Err(
                "Usage: mechrevo-rust-proto [--pipe=NAME] [--once] [--interval-ms=N] [--allow-non-interactive]",
            );
        }
    }
    Ok(cfg)
}
fn main() -> io::Result<()> {
    let cfg = config(std::env::args().skip(1)).map_err(io::Error::other)?;
    let instance = win::instance()?;
    if cfg.once {
        let stop = std::sync::Arc::new(pipe::Event::new()?);
        let _ctrl = pipe::Console::listen(&stop)?;
        let Some(row) = telemetry::Telemetry::new(&stop).sample(&instance, 1) else {
            return Ok(());
        };
        return writeln!(io::stdout().lock(), "{row}");
    }
    server::run(cfg, instance)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_sampling_interval() {
        for ms in [1, 999, 1000, 60000, 60001, u32::MAX as u64, u64::MAX] {
            let cfg = config(std::iter::once(format!("--interval-ms={ms}")));
            assert_eq!(cfg.is_ok(), (1000..=60000).contains(&ms));
        }
    }
    #[test]
    fn safe_cli() {
        let default = config(std::iter::empty()).unwrap();
        assert_eq!(default.pipe, "Mechrevo.Control.RustProto.v1");
        assert_eq!(default.interval, Duration::from_secs(1));
        assert!(!default.allow_non_interactive);
        for arg in [
            "--pipe=MECHREVO.Control.V1",
            "--pipe=Mechrevo.Control.v1.",
            "--pipe=",
            r"--pipe=\\.\pipe\Mechrevo.Control.v1",
            "--interval-ms=0",
            "--interval-ms=-1",
            "service",
        ] {
            assert!(config(std::iter::once(arg.to_owned())).is_err());
        }
    }
}
