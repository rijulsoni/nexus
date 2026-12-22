//! Read-only platform preflight. Permission does not imply a working adapter.
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Granted,
    NotGranted,
    Unchecked,
}

impl fmt::Display for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Granted => "granted",
            Self::NotGranted => "not granted",
            Self::Unchecked => "not checked",
        })
    }
}

#[derive(Debug)]
pub struct Permissions {
    pub listen: Access,
    pub post: Access,
    pub screen: Access,
}

#[cfg(not(target_os = "macos"))]
pub fn preflight() -> Permissions {
    Permissions {
        listen: Access::Unchecked,
        post: Access::Unchecked,
        screen: Access::Unchecked,
    }
}

#[cfg(target_os = "macos")]
pub fn preflight() -> Permissions {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightListenEventAccess() -> bool;
        fn CGPreflightPostEventAccess() -> bool;
        fn CGPreflightScreenCaptureAccess() -> bool;
    }
    fn access(value: bool) -> Access {
        if value {
            Access::Granted
        } else {
            Access::NotGranted
        }
    }
    // SAFETY: These macOS 10.15+ CoreGraphics queries take no arguments
    // and return C bool. They neither request permission nor install hooks.
    unsafe {
        Permissions {
            listen: access(CGPreflightListenEventAccess()),
            post: access(CGPreflightPostEventAccess()),
            screen: access(CGPreflightScreenCaptureAccess()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unchecked_is_distinct_from_denied() {
        assert_eq!(Access::Unchecked.to_string(), "not checked");
        assert_ne!(
            Access::Unchecked.to_string(),
            Access::NotGranted.to_string()
        );
    }
}
