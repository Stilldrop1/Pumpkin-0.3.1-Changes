//! Why something did not work.
use core::fmt::{self, Display, Formatter};

pub type Result<T = ()> = core::result::Result<T, Status>;

/// Why the server did not do something, or why a mod does not go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Status {
    /// Not possible at this time, such as asking for a block while things are declared.
    WrongScope = 1,
    /// The data makes no sense. The call can not succeed after this.
    Malformed = 2,
    /// More than a mod can ask for. The call can not succeed after this.
    Limit = 3,
    /// The call failed. A mod that returns this does not run again until the server restarts.
    Fatal = 4,
    /// The mod does not have the permission, or another mod refused.
    Denied = 5,
    /// The world, entity, function or other thing is not there.
    InvalidTarget = 6,
    /// Something else is using the target. Asking later helps.
    Conflict = 7,
    /// This server does not know the operation.
    Unsupported = 8,
    /// The place is not loaded.
    Unloaded = 11,
}

impl Status {
    pub(crate) const fn read(number: u32) -> Result {
        Err(match number {
            0 => return Ok(()),
            1 => Self::WrongScope,
            2 => Self::Malformed,
            3 => Self::Limit,
            5 => Self::Denied,
            6 => Self::InvalidTarget,
            7 => Self::Conflict,
            8 => Self::Unsupported,
            11 => Self::Unloaded,
            _ => Self::Fatal,
        })
    }
}

impl Display for Status {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::WrongScope => "not possible in this call",
            Self::Malformed => "malformed data",
            Self::Limit => "a limit was exceeded",
            Self::Fatal => "the call failed",
            Self::Denied => "denied",
            Self::InvalidTarget => "the target is gone",
            Self::Conflict => "something else is using the target",
            Self::Unsupported => "not supported",
            Self::Unloaded => "the place is not loaded",
        })
    }
}

impl core::error::Error for Status {}

#[cfg(test)]
mod tests {
    use super::Status;

    #[test]
    fn every_error_is_explained() {
        let guide = include_str!("../HOWTO.md");
        for number in 1..=64 {
            if let Err(status) = Status::read(number) {
                assert!(
                    guide.contains(&alloc::format!("| `{status:?}` |")),
                    "{status:?}"
                );
            }
        }
    }
}
