//! Remote images, fetched by the window after the user's gesture only
//! (window-reading.md, section 6; CONT-06, CONT-07), through `owl_net::http`: `http` and `https`
//! only, no cookie, no Referer, nothing that names the user or the mail;
//! 10 MB and 15 s an image, six at once; never an address of this computer
//! or its network. The bytes go to the reader, which decodes them: the
//! window never does. A test gives its own [`Web`], which notes what it is
//! asked and fetches nothing.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iced::futures::StreamExt;
use iced::futures::stream;

/// An image's time, from the first lookup to its last byte.
pub const MOST_TIME: Duration = Duration::from_secs(15);
/// Images fetched at once.
pub const AT_ONCE: usize = 6;

/// Where remote images come from.
#[derive(Clone)]
pub enum Web {
    /// The network, as described above.
    Http,
    /// A test's: notes each address, answers from its function.
    Fake(Arc<FakeWeb>),
}

impl fmt::Debug for Web {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Web::Http => f.write_str("Http"),
            Web::Fake(_) => f.write_str("Fake"),
        }
    }
}

impl PartialEq for Web {
    fn eq(&self, other: &Web) -> bool {
        match (self, other) {
            (Web::Http, Web::Http) => true,
            (Web::Fake(a), Web::Fake(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Eq for Web {}

impl std::hash::Hash for Web {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
    }
}

/// What a test's web answers for an address.
type Answering = Box<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// A test's web: what it was asked, in order, and what it answers.
pub struct FakeWeb {
    asked: Mutex<Vec<String>>,
    answer: Answering,
}

impl FakeWeb {
    pub fn new(answer: impl Fn(&str) -> Option<Vec<u8>> + Send + Sync + 'static) -> Arc<FakeWeb> {
        Arc::new(FakeWeb {
            asked: Mutex::new(Vec::new()),
            answer: Box::new(answer),
        })
    }

    /// Every address asked so far.
    pub fn asked(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl Web {
    /// Each of `urls` fetched, six at once: its bytes, or none when it
    /// did not come.
    pub async fn fetch_all(&self, urls: Vec<String>) -> Vec<(String, Option<Vec<u8>>)> {
        stream::iter(urls)
            .map(|url| async move {
                let bytes = self.fetch(&url).await;
                (url, bytes)
            })
            .buffer_unordered(AT_ONCE)
            .collect()
            .await
    }

    async fn fetch(&self, url: &str) -> Option<Vec<u8>> {
        match self {
            Web::Fake(fake) => {
                fake.asked
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(url.to_owned());
                (fake.answer)(url)
            }
            Web::Http => match tokio::time::timeout(
                MOST_TIME,
                owl_net::http::get(url, &owl_net::http::Reach::internet()),
            )
            .await
            {
                Ok(Ok(bytes)) => Some(bytes),
                Ok(Err(why)) => {
                    // The address is the mail's: not logged.
                    tracing::info!(%why, "a remote image did not come");
                    None
                }
                Err(_) => {
                    tracing::info!("a remote image took more than 15 s");
                    None
                }
            },
        }
    }
}
