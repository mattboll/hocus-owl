//! hocus-owl's secrets and the sign-in interface (foundations.md,
//! section 7, decision 0006). App passwords live in the Secret Service,
//! one item per account; with GNOME's accounts nothing is stored. No
//! plain-file fallback: without a keyring, an account cannot use an app
//! password, and says why.

mod keyring;
mod secret;
mod sign_in;

pub use keyring::{Keyring, KeyringError};
pub use secret::Secret;
pub use sign_in::{
    AppPasswordSignIn, Credentials, GoaSignIn, ScriptedSignIn, SignIn, SignInOutcome,
};
