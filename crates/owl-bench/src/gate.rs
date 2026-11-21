//! The Gmail gate (foundations.md, section 8): tests on the Gmail test
//! account are `#[ignore]`d, named `gmail::…`, left out of CI's profile,
//! and run only on purpose, with `OWL_TEST_GMAIL` naming the account.

use std::ffi::OsString;
use std::fmt;

/// The variable that names the Gmail test account. It is read from the
/// test's own process: the one variable of the developer's a test may read.
pub const VARIABLE: &str = "OWL_TEST_GMAIL";

/// A Gmail test run without the account named, or named wrongly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoTestAccount(pub String);

impl fmt::Display for NoTestAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}; run the Gmail tests on purpose only: \
             {VARIABLE}=<the test account's address> cargo nextest run --run-ignored only gmail::",
            self.0
        )
    }
}

impl std::error::Error for NoTestAccount {}

/// The Gmail test account's address; the test fails, saying how to run it,
/// without one.
pub fn gmail_test_account() -> String {
    test_account_from(|name| std::env::var_os(name)).unwrap_or_else(|refused| panic!("{refused}"))
}

/// [`gmail_test_account`] from `lookup` rather than the environment.
pub fn test_account_from(
    lookup: impl Fn(&str) -> Option<OsString>,
) -> Result<String, NoTestAccount> {
    let value = lookup(VARIABLE).ok_or_else(|| NoTestAccount(format!("{VARIABLE} is not set")))?;
    let address = value
        .into_string()
        .map_err(|_| NoTestAccount(format!("{VARIABLE} is not UTF-8")))?;
    let address = address.trim().to_owned();
    match address.split_once('@') {
        Some((local, domain)) if !local.is_empty() && domain.contains('.') => Ok(address),
        _ => Err(NoTestAccount(format!("{VARIABLE} is not an address"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_the_variable_the_gate_stays_shut() {
        let refused = test_account_from(|_| None).unwrap_err();
        assert!(refused.to_string().contains("OWL_TEST_GMAIL"), "{refused}");
        assert!(test_account_from(|_| Some("not an address".into())).is_err());
        assert_eq!(
            test_account_from(|_| Some(" test@example.com\n".into())),
            Ok("test@example.com".to_owned())
        );
    }
}
