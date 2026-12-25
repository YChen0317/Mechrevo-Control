#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    Busy,
    Denied,
    Unavailable,
    Timeout,
    Mismatch,
    Backup,
    Rollback,
}
impl Fault {
    pub fn code(self) -> &'static str {
        match self {
            Self::Busy => "Busy",
            Self::Denied => "AccessDenied",
            Self::Unavailable | Self::Backup => "CapabilityUnavailable",
            Self::Timeout => "Timeout",
            Self::Mismatch | Self::Rollback => "ReadbackMismatch",
        }
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::Denied => "Interactive client required",
            Self::Unavailable => "Verified Dove4 Rev05 and a readable device are required",
            Self::Busy => "Device is busy or the preflight state changed",
            Self::Timeout => "Outcome unknown. Refresh before making a new request.",
            Self::Mismatch => "Requested state was not confirmed by readback",
            Self::Backup => {
                "Daily Smooth backup missing, corrupt or unsafe. Inspect the protected store."
            }
            Self::Rollback => {
                "Daily Smooth rollback unconfirmed. The original backup has been retained."
            }
        }
    }
}
pub type Result<T> = std::result::Result<T, Fault>;
