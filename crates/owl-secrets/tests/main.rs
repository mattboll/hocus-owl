//! The crate's integration tests: one program, each test file a module.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test fails by panicking"
)]

use std::sync::{Arc, Mutex};

mod keyring;
mod sign_in;

fn account(id: &str) -> owl_types::AccountId {
    owl_types::AccountId::try_from(id.to_owned()).unwrap()
}

/// Everything logged, at every level and from every crate, from the test's
/// thread, while it lasts.
struct Logs {
    text: Arc<Mutex<Vec<u8>>>,
    _guard: tracing::subscriber::DefaultGuard,
}

impl Logs {
    fn capture() -> Logs {
        let text = Arc::new(Mutex::new(Vec::<u8>::new()));
        let writer = {
            let text = text.clone();
            move || Captured(text.clone())
        };
        let guard = tracing::subscriber::set_default(
            tracing_subscriber::fmt()
                .with_max_level(tracing::Level::TRACE)
                .with_writer(writer)
                .finish(),
        );
        Logs {
            text,
            _guard: guard,
        }
    }

    /// What was logged so far.
    fn text(&self) -> String {
        String::from_utf8(self.text.lock().unwrap().clone()).unwrap()
    }
}

struct Captured(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
