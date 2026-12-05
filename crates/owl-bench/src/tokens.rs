//! The access tokens the bench's Google gives (the fake GOA's) and its
//! Gmail layer and SMTP take: plain data, on every system.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The access tokens Google gave, as Gmail checks them: who they are for,
/// until when, and whether they were revoked. Cloned, it is the same set.
#[derive(Debug, Clone, Default)]
pub struct Tokens {
    issued: Arc<Mutex<Vec<Token>>>,
}

#[derive(Debug)]
struct Token {
    value: String,
    identity: String,
    expires: Instant,
    revoked: bool,
}

/// Tokens are unique in the test's process, whatever set issued them.
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

impl Tokens {
    /// A new token for `identity`, good for `lifetime`.
    pub fn issue(&self, identity: &str, lifetime: Duration) -> String {
        self.issue_until(identity, Instant::now() + lifetime)
    }

    pub(crate) fn issue_until(&self, identity: &str, expires: Instant) -> String {
        let n = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        let value = format!("ya29.owl-bench-{:x}-{n}", std::process::id());
        self.lock().push(Token {
            value: value.clone(),
            identity: identity.to_owned(),
            expires,
            revoked: false,
        });
        value
    }

    /// Whether Gmail takes `token` from `user` now: issued for that
    /// address (dots aside, on gmail.com), not expired, not revoked.
    pub fn accepts(&self, user: &str, token: &str) -> bool {
        let now = Instant::now();
        self.lock().iter().any(|t| {
            t.value == token && same_identity(&t.identity, user) && !t.revoked && now < t.expires
        })
    }

    /// Every token issued so far, for a test to look for in logs.
    pub fn issued(&self) -> Vec<String> {
        self.lock().iter().map(|t| t.value.clone()).collect()
    }

    /// Every token of `identity` refused from now on, as when the user
    /// revoked hocus-owl's access or changed their password.
    pub fn revoke(&self, identity: &str) {
        for token in self.lock().iter_mut() {
            if same_identity(&token.identity, identity) {
                token.revoked = true;
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Token>> {
        self.issued.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Gmail ignores dots in a gmail.com address's local part, and case; GOA
/// keeps the identity as the user typed it (spike 12).
fn same_identity(a: &str, b: &str) -> bool {
    fn plain(address: &str) -> String {
        let lower = address.to_lowercase();
        match lower.rsplit_once('@') {
            Some((local, "gmail.com" | "googlemail.com")) => {
                format!("{}@gmail.com", local.replace('.', ""))
            }
            _ => lower,
        }
    }
    plain(a) == plain(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identities_compare_as_gmail_does() {
        assert!(same_identity(
            "_Ada.Lovelace@gmail.com",
            "_adalovelace@gmail.com"
        ));
        assert!(same_identity(
            "_ada.lovelace@googlemail.com",
            "_adalovelace@gmail.com"
        ));
        assert!(!same_identity(
            "ada.lovelace@example.com",
            "adalovelace@example.com"
        ));
        assert!(same_identity("Ada@Example.com", "ada@example.com"));
    }

    #[test]
    fn a_token_lasts_its_lifetime_and_no_more() {
        let tokens = Tokens::default();
        let token = tokens.issue("_ada.lovelace@gmail.com", Duration::from_secs(60));
        assert!(tokens.accepts("_adalovelace@gmail.com", &token));
        assert!(!tokens.accepts("_bruno@gmail.com", &token));
        assert!(!tokens.accepts("_adalovelace@gmail.com", "ya29.other"));
        let gone = tokens.issue("ada@example.com", Duration::ZERO);
        assert!(!tokens.accepts("ada@example.com", &gone));
        tokens.revoke("_adalovelace@gmail.com");
        assert!(!tokens.accepts("_adalovelace@gmail.com", &token));
    }
}
