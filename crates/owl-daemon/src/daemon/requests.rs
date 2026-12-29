//! The link's requests, answered by domain, as `owl_link::request` sorts
//! them: a request added to one domain touches only its file. The reading
//! requests are `crate::reading`'s.

mod accounts;
mod drafts;
mod gestures;
mod settings;
mod window;

pub(super) use accounts::handle as accounts;
pub(super) use drafts::handle as drafts;
pub(super) use gestures::handle as gestures;
pub(super) use settings::handle as settings;
pub(super) use window::handle as window;
