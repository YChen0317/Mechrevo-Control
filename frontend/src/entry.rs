use crate::protocol::{PIPE, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub pipe: String,
    pub open_token: Option<String>,
    pub demo: bool,
    pub minimized: bool,
    pub window_only: bool,
    pub diagnostic: bool,
}
pub fn pipe_name(name: &str) -> bool {
    (1..=200).contains(&name.len())
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
fn valid_token(token: &str) -> bool {
    token.split_once('-').is_some_and(|(pid, seq)| {
        (1..=10).contains(&pid.len())
            && (1..=20).contains(&seq.len())
            && pid.bytes().chain(seq.bytes()).all(|b| b.is_ascii_digit())
    })
}
impl Options {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self> {
        let mut opt = Self {
            pipe: PIPE.to_owned(),
            open_token: None,
            demo: false,
            minimized: false,
            window_only: false,
            diagnostic: false,
        };
        let mut custom = false;
        let mut iter = args.into_iter();
        while let Some(arg) = iter.next() {
            let lower = arg.to_ascii_lowercase();
            match lower.as_str() {
                "--demo" => opt.demo = true,
                "--minimized" => opt.minimized = true,
                "--window-only" => opt.window_only = true,
                "--allow-elevated" => opt.diagnostic = true,
                _ if !custom && (lower.starts_with("--pipe=") || lower == "--pipe") => {
                    let name = arg
                        .split_once('=')
                        .map(|(_, s)| s.to_owned())
                        .or_else(|| iter.next())
                        .unwrap_or_default();
                    if !pipe_name(&name) || name.starts_with("--") {
                        return Err("本地管道名称无效".into());
                    }
                    opt.pipe = name;
                    custom = true;
                }
                _ if lower.starts_with("--open-token=")
                    && opt.open_token.is_none()
                    && valid_token(&arg[13..]) =>
                {
                    opt.open_token = Some(arg[13..].to_owned());
                }
                _ => return Err("启动参数无效".into()),
            }
        }
        Ok(opt)
    }
    pub fn isolated(&self) -> bool {
        self.demo || self.diagnostic
    }
    pub fn key(&self) -> String {
        self.pipe.to_ascii_lowercase()
    }
    pub fn suffix(&self) -> String {
        if self.diagnostic {
            format!(
                "{}Diagnostic_{}",
                if self.demo { "Demo" } else { "" },
                self.key()
            )
        } else if self.demo {
            "Demo".into()
        } else if self.pipe.eq_ignore_ascii_case(PIPE) {
            "Live_Mechrevo_Control_v1".into()
        } else {
            format!("LivePipe_{}", self.key())
        }
    }
    pub fn legacy_suffix(&self) -> Option<String> {
        let name = format!("Live_{}", self.pipe.replace('.', "_"));
        if self.isolated()
            || name == self.suffix()
            || (name.eq_ignore_ascii_case("Live_Mechrevo_Control_v1")
                && !self.pipe.eq_ignore_ascii_case(PIPE))
        {
            None
        } else {
            Some(name)
        }
    }
    pub fn opened(&self) -> Option<String> {
        if self.isolated() {
            return None;
        }
        self.open_token
            .as_ref()
            .map(|s| format!(r"Local\MechrevoControl.Frontend.Opened.{s}"))
    }
    pub fn hosted(&self, ready: bool) -> bool {
        !self.isolated() && (self.window_only || ready)
    }
    pub fn frontend(&self, kind: &str) -> String {
        format!(
            r"Local\MechrevoControl.Frontend.{kind}.{}",
            if kind == "TrayChanged" {
                self.key()
            } else {
                self.suffix()
            }
        )
    }
    pub fn tray(&self, kind: &str) -> String {
        format!(r"Local\MechrevoControl.Tray.{kind}.{}", self.key())
    }
    pub fn write_mutex(&self) -> String {
        format!(r"Local\MechrevoControl.ControlWrite.{}", self.key())
    }
}
pub const DISPLAY_MUTEX: &str = r"Local\MechrevoControl.DisplayChange";
pub fn authorized(kind: u32, elevated: Option<bool>, diagnostic: bool) -> bool {
    match kind {
        1 => elevated.is_some_and(|e| !e || diagnostic),
        2 => diagnostic,
        3 => true,
        _ => false,
    }
}
