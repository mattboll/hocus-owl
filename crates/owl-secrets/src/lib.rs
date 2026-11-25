//! hocus-owl's secrets and the sign-in interface (foundations.md,
//! section 7, decision 0006, copy.md section 5). App passwords live in the
//! Secret Service, one item per account; with GNOME's accounts nothing is
//! stored, a token is asked for each connection. No plain-file fallback:
//! without a keyring, an account cannot use an app password, and says why.

mod goa;
mod keyring;
mod secret;
mod sign_in;
pub mod words;

pub use goa::{
    GoaChanges, GoaLookup, GoaSignIn, GoaStanding, GoogleAccount, Touched, UNKNOWN_LIFETIME,
};
pub use keyring::{Keyring, KeyringError};
pub use secret::Secret;
pub use sign_in::{
    AppPasswordSignIn, Credentials, RENEW_BEFORE, ScriptedSignIn, SignIn, SignInOutcome, Who,
};
