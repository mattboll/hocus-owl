//! The crate's integration tests: one program, each test file a module.

mod keyring;
mod sign_in;

fn account(id: &str) -> owl_types::AccountId {
    owl_types::AccountId::try_from(id.to_owned()).unwrap()
}
