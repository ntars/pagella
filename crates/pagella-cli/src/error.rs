//! Exit-code contract and CLI error type.
//!
//! Exit codes are part of the public CLI contract:
//! - `0` success
//! - `1` runtime error
//! - `2` usage error
//! - `3` validation / gate failure

use std::fmt;

/// Success.
pub const EXIT_SUCCESS: u8 = 0;
/// Runtime failure.
pub const EXIT_RUNTIME: u8 = 1;
/// Command-line usage error.
pub const EXIT_USAGE: u8 = 2;
/// A validation or benchmark gate did not pass.
pub const EXIT_VALIDATION: u8 = 3;

/// Errors that terminate a CLI invocation with a contract exit code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    /// Bad invocation: unknown command, missing or invalid option.
    Usage(String),
    /// The command was understood but failed at runtime.
    Runtime(String),
    /// The command ran but its validation or gate did not pass.
    Validation(String),
}

impl CliError {
    /// Returns the exit code associated with this error.
    #[must_use]
    pub const fn code(&self) -> u8 {
        match self {
            Self::Usage(_) => EXIT_USAGE,
            Self::Runtime(_) => EXIT_RUNTIME,
            Self::Validation(_) => EXIT_VALIDATION,
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) | Self::Runtime(message) | Self::Validation(message) => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for CliError {}
