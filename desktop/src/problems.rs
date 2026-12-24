//! Gives the names of the interface to what goes wrong in the core.

use crate::ui::Problem;
use navette_client::app::{self, Failure};

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Unreachable => Self::Unreachable,
            Failure::NoLocalNetwork => Self::NoLocalNetwork,
            Failure::NotARelay => Self::NotARelay,
            Failure::InvalidAddress => Self::InvalidAddress,
            Failure::NoSetupCode => Self::NoSetupCode,
            Failure::NotSetUp => Self::NotSetUp,
            Failure::Refused => Self::Refused,
            Failure::Removed => Self::Removed,
            Failure::Busy => Self::Busy,
            Failure::OtherDeviceLeft => Self::OtherDeviceLeft,
            Failure::InvalidCode => Self::InvalidCode,
            Failure::ExpiredCode => Self::ExpiredCode,
            Failure::CodeNotFound => Self::CodeNotFound,
            Failure::InvalidWords => Self::InvalidWords,
            Failure::InvalidName => Self::InvalidName,
            Failure::TooLarge => Self::TooLarge,
            Failure::TooManyItems => Self::TooManyItems,
            Failure::NoRecipient => Self::NoRecipient,
            Failure::NoNetwork => Self::NoNetwork,
            Failure::NotFound => Self::NotFound,
            Failure::NotAllowed => Self::NotAllowed,
            Failure::Storage => Self::Storage,
            // The person knows it.
            Failure::Cancelled => Self::None,
            Failure::InvalidKey => Self::InvalidKey,
            Failure::KeyRights => Self::KeyRights,
            Failure::SeveralAccounts => Self::SeveralAccounts,
            Failure::OtherAccount => Self::OtherAccount,
            Failure::Damaged => Self::Damaged,
            Failure::Unexpected => Self::Unexpected,
        }
    }
}

/// The same failures say something else when Cloudflare gives them.
pub(crate) fn of_cloudflare(failure: Failure) -> Problem {
    match failure {
        Failure::Unreachable => Problem::CloudflareUnreachable,
        Failure::Busy => Problem::CloudflareBusy,
        Failure::TooManyItems => Problem::TooManyRelays,
        failure => failure.into(),
    }
}

/// When a device is renamed, the core does not say that it is the name that it refuses.
pub(crate) fn of_name(failure: Failure) -> Problem {
    if failure == Failure::Unexpected { Problem::InvalidName } else { failure.into() }
}

/// And when GitHub does.
pub(crate) fn of_github(failure: Failure) -> Problem {
    if failure == Failure::Unreachable { Problem::GithubUnreachable } else { failure.into() }
}

impl From<app::Problem> for Problem {
    fn from(problem: app::Problem) -> Self {
        match problem {
            app::Problem::Conflict => Self::Conflict,
            app::Problem::Removed => Self::Removed,
            app::Problem::Refused => Self::RelayRefused,
            app::Problem::WrongRecoveryKey => Self::WrongRecoveryKey,
            app::Problem::RelayFull => Self::RelayFull,
            app::Problem::NeedsUpdate => Self::NeedsUpdate,
            app::Problem::Storage => Self::Storage,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_is_refused_is_explained() {
        assert_eq!(of_name(Failure::Unexpected), Problem::InvalidName);
        assert_eq!(of_name(Failure::Storage), Problem::Storage);
    }
}
