//! No GNOME accounts off Linux: they answer as on a Linux session without a
//! bus, and an account signs in with an app password.

use std::convert::Infallible;

use super::{GoaLookup, GoaStanding, GoogleAccount, Touched};
use crate::sign_in::{SignIn, SignInOutcome, Who};
use crate::words;

/// Signing in through GNOME's accounts, which are not there.
#[derive(Debug, Clone)]
pub struct GoaSignIn;

impl GoaSignIn {
    pub fn session(_address: Option<String>) -> GoaSignIn {
        GoaSignIn
    }

    pub async fn find(&self, who: &Who<'_>) -> GoaLookup {
        GoaLookup::Unanswered(unavailable(who))
    }

    pub async fn standing(&self, _who: &Who<'_>) -> GoaStanding {
        GoaStanding::Unanswered
    }

    pub async fn google_accounts(&self) -> Option<Vec<GoogleAccount>> {
        None
    }

    pub async fn changes(&self) -> Option<GoaChanges> {
        None
    }
}

/// Changes that never come: none is ever made.
#[derive(Debug)]
pub struct GoaChanges(Infallible);

impl GoaChanges {
    pub async fn next(&mut self) -> bool {
        match self.0 {}
    }

    pub async fn next_touched(&mut self) -> Option<Touched> {
        match self.0 {}
    }
}

impl SignIn for GoaSignIn {
    async fn credentials(&self, who: &Who<'_>) -> SignInOutcome {
        unavailable(who)
    }
}

fn unavailable(who: &Who<'_>) -> SignInOutcome {
    SignInOutcome::Unavailable {
        words: words::goa_unavailable(who.name),
    }
}
