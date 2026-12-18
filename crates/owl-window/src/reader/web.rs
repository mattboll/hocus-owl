//! Remote images, fetched by the window after the user's gesture only
//! (window-reading.md, section 6; CONT-06, CONT-07): `http` and `https`
//! only, no cookie, no Referer, nothing that names the user or the mail;
//! 10 MB and 15 s an image, six at once; never an address of this computer
//! or its network. The bytes go to the reader, which decodes them: the
//! window never does. A test gives its own [`Web`], which notes what it is
//! asked and fetches nothing.

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iced::futures::StreamExt;
use iced::futures::stream;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use url::{Host, Url};

/// An image's bytes, at most.
pub const MOST_BYTES: usize = 10 << 20;
/// An image's time, from the first lookup to its last byte.
pub const MOST_TIME: Duration = Duration::from_secs(15);
/// Images fetched at once.
pub const AT_ONCE: usize = 6;
/// Redirections followed, `http(s)` only: a newsletter's image often goes
/// through a tracker, then a CDN, then its own host.
const REDIRECTS: usize = 6;
/// One address's connection: the next of the name's is tried after it.
const CONNECT_TIME: Duration = Duration::from_secs(5);
/// A response's head, at most.
const MOST_HEAD: usize = 32 << 10;
/// The same for every user of the program.
const USER_AGENT: &str = "Mozilla/5.0 (compatible; hocus-owl)";
/// What the reader decodes (`owl-reader`'s `sniff`).
const ACCEPT: &str = "image/webp,image/png,image/jpeg,image/gif,*/*;q=0.5";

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
            Web::Http => match tokio::time::timeout(MOST_TIME, get(url)).await {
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

/// Why an image did not come: never its address.
#[derive(Debug)]
enum Failed {
    Address,
    Refused,
    Io(std::io::Error),
    Status(u16),
    TooLarge,
    Response,
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failed::Address => f.write_str("not an http(s) address"),
            Failed::Refused => f.write_str("an address of this computer or its network"),
            Failed::Io(e) => write!(f, "{e}"),
            Failed::Status(code) => write!(f, "the server answered {code}"),
            Failed::TooLarge => f.write_str("more than 10 MB"),
            Failed::Response => f.write_str("an answer that does not read"),
        }
    }
}

impl From<std::io::Error> for Failed {
    fn from(e: std::io::Error) -> Failed {
        Failed::Io(e)
    }
}

/// `url`'s body, following a few redirections.
async fn get(url: &str) -> Result<Vec<u8>, Failed> {
    let mut url = Url::parse(url).map_err(|_| Failed::Address)?;
    for _ in 0..=REDIRECTS {
        match get_once(&url).await? {
            Answer::Body(bytes) => return Ok(bytes),
            Answer::Moved(location) => {
                url = url.join(&location).map_err(|_| Failed::Address)?;
            }
        }
    }
    Err(Failed::Status(310))
}

enum Answer {
    Body(Vec<u8>),
    Moved(String),
}

async fn get_once(url: &Url) -> Result<Answer, Failed> {
    let tls = match url.scheme() {
        "https" => true,
        "http" => false,
        _ => return Err(Failed::Address),
    };
    let host = match url.host() {
        Some(Host::Domain(d)) => d.to_owned(),
        Some(Host::Ipv4(ip)) => ip.to_string(),
        Some(Host::Ipv6(ip)) => ip.to_string(),
        None => return Err(Failed::Address),
    };
    let port = url.port_or_known_default().ok_or(Failed::Address)?;
    let addresses: Vec<_> = tokio::net::lookup_host((host.as_str(), port))
        .await?
        .collect();
    let public: Vec<SocketAddr> = addresses.into_iter().filter(|a| public(a.ip())).collect();
    if public.is_empty() {
        return Err(Failed::Refused);
    }
    let tcp = connect(&public).await?;
    let mut target = url.path().to_owned();
    if let Some(query) = url.query() {
        target.push('?');
        target.push_str(query);
    }
    // An IPv6 host keeps its brackets in the field.
    let named = url.host_str().unwrap_or(&host);
    let host_field = match url.port() {
        Some(port) => format!("{named}:{port}"),
        None => named.to_owned(),
    };
    // No cookie, no Referer, a user agent that names no one: shaped as a
    // browser's, which some image hosts refuse to answer without; the
    // types the reader decodes, so that a CDN choosing by `Accept` does
    // not send AVIF.
    let request = format!(
        "GET {target} HTTP/1.1\r\nHost: {host_field}\r\nUser-Agent: {USER_AGENT}\r\n\
         Accept: {ACCEPT}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
    );
    if tls {
        let name = ServerName::try_from(host.clone()).map_err(|_| Failed::Address)?;
        let config = owl_net::system().ok_or(Failed::Refused)?;
        let stream = tokio_rustls::TlsConnector::from(config)
            .connect(name, tcp)
            .await?;
        exchange(stream, &request).await
    } else {
        exchange(tcp, &request).await
    }
}

/// The first of `addresses` that answers, each in turn: a name's first
/// address may be one this computer cannot reach (IPv6 without a route).
async fn connect(addresses: &[SocketAddr]) -> Result<TcpStream, Failed> {
    let mut why = Failed::Refused;
    for address in addresses {
        match tokio::time::timeout(CONNECT_TIME, TcpStream::connect(address)).await {
            Ok(Ok(tcp)) => return Ok(tcp),
            Ok(Err(e)) => why = Failed::Io(e),
            Err(_) => why = Failed::Io(std::io::ErrorKind::TimedOut.into()),
        }
    }
    Err(why)
}

async fn exchange(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    request: &str,
) -> Result<Answer, Failed> {
    stream.write_all(request.as_bytes()).await?;
    stream.flush().await?;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 16 << 10];
    loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n]);
        if bytes.len() > MOST_BYTES + MOST_HEAD {
            return Err(Failed::TooLarge);
        }
        // A server that keeps the connection open despite `close` would
        // hold the image until its 15 s: the answer ends with its body.
        if whole(&bytes)? {
            break;
        }
    }
    answer(&bytes)
}

/// A response's head: its status, and how its body ends.
struct Head {
    status: u16,
    length: Option<usize>,
    chunked: bool,
    location: Option<String>,
    /// Where its body starts.
    body: usize,
}

/// The head of `bytes`, once it has come whole.
fn head(bytes: &[u8]) -> Result<Option<Head>, Failed> {
    let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else {
        return if bytes.len() > MOST_HEAD {
            Err(Failed::Response)
        } else {
            Ok(None)
        };
    };
    if end > MOST_HEAD {
        return Err(Failed::Response);
    }
    let head = std::str::from_utf8(&bytes[..end]).map_err(|_| Failed::Response)?;
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or(Failed::Response)?;
    let mut out = Head {
        status,
        length: None,
        chunked: false,
        location: None,
        body: end + 4,
    };
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Err(Failed::Response);
        };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => {
                out.length = Some(value.parse::<usize>().map_err(|_| Failed::Response)?);
            }
            "transfer-encoding" => out.chunked = value.to_ascii_lowercase().contains("chunked"),
            "location" => out.location = Some(value.to_owned()),
            _ => {}
        }
    }
    if out.length.is_some_and(|l| l > MOST_BYTES) {
        return Err(Failed::TooLarge);
    }
    Ok(Some(out))
}

/// Whether `bytes` hold a whole response: its head, and its body to the
/// length it gave or to its last chunk.
fn whole(bytes: &[u8]) -> Result<bool, Failed> {
    let Some(head) = head(bytes)? else {
        return Ok(false);
    };
    let body = &bytes[head.body..];
    Ok(if head.chunked {
        body.ends_with(b"0\r\n\r\n") && unchunk(body).is_ok()
    } else if let Some(length) = head.length {
        body.len() >= length
    } else {
        matches!(head.status, 204 | 304)
    })
}

/// A whole HTTP/1.1 response, read to its end.
fn answer(bytes: &[u8]) -> Result<Answer, Failed> {
    let Head {
        status,
        length,
        chunked,
        location,
        body,
    } = head(bytes)?.ok_or(Failed::Response)?;
    let body = &bytes[body..];
    match status {
        200 => {}
        301 | 302 | 303 | 307 | 308 => {
            return location.map(Answer::Moved).ok_or(Failed::Response);
        }
        other => return Err(Failed::Status(other)),
    }
    let body = if chunked {
        unchunk(body)?
    } else {
        match length {
            Some(length) => body.get(..length).ok_or(Failed::Response)?.to_vec(),
            None => body.to_vec(),
        }
    };
    if body.len() > MOST_BYTES {
        return Err(Failed::TooLarge);
    }
    Ok(Answer::Body(body))
}

/// A chunked body's bytes (RFC 9112, 7.1), its extensions and trailers
/// left.
fn unchunk(mut body: &[u8]) -> Result<Vec<u8>, Failed> {
    let mut out = Vec::new();
    loop {
        let line_end = body
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or(Failed::Response)?;
        let line = std::str::from_utf8(&body[..line_end]).map_err(|_| Failed::Response)?;
        let size = line.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size, 16).map_err(|_| Failed::Response)?;
        body = &body[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if out.len() + size > MOST_BYTES {
            return Err(Failed::TooLarge);
        }
        out.extend_from_slice(body.get(..size).ok_or(Failed::Response)?);
        body = body.get(size + 2..).ok_or(Failed::Response)?;
    }
}

/// An address on the Internet: never this computer, its network, or a
/// mail's way to reach them.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.octets()[0] == 100 && (v4.octets()[1] & 0xC0) == 64)
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (first & 0xFE00) == 0xFC00
                || (first & 0xFFC0) == 0xFE80
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| !public(IpAddr::V4(v4))))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_response_by_length_by_chunks_or_moved() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcdef";
        assert!(matches!(answer(plain), Ok(Answer::Body(b)) if b == b"abc"));
        let chunked =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3;x=y\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
        assert!(matches!(answer(chunked), Ok(Answer::Body(b)) if b == b"abcde"));
        let moved = b"HTTP/1.1 302 Found\r\nLocation: /b.png\r\n\r\n";
        assert!(matches!(answer(moved), Ok(Answer::Moved(l)) if l == "/b.png"));
        assert!(matches!(
            answer(b"HTTP/1.1 404 Not Found\r\n\r\n"),
            Err(Failed::Status(404))
        ));
        assert!(answer(b"garbage").is_err());
    }

    #[tokio::test]
    async fn an_answer_ends_with_its_body_on_a_connection_left_open() {
        // By length, then by chunks: the server never closes.
        for response in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nGIF8"[..],
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nGI\r\n2\r\nF8\r\n0\r\n\r\n"[..],
        ] {
            let (ours, mut theirs) = tokio::io::duplex(1 << 16);
            theirs.write_all(response).await.unwrap();
            let got = tokio::time::timeout(Duration::from_secs(5), exchange(ours, "GET / HTTP/1.1\r\n\r\n"))
                .await
                .expect("the answer ends with its body");
            assert!(matches!(got, Ok(Answer::Body(b)) if b == b"GIF8"));
            drop(theirs);
        }
        // A length beyond the limit is refused from the head.
        let big = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            MOST_BYTES + 1
        );
        assert!(matches!(whole(big.as_bytes()), Err(Failed::TooLarge)));
    }

    #[tokio::test]
    async fn the_next_address_is_tried_when_one_does_not_answer() {
        // Bound and never listening: the kernel refuses every connection
        // to it, and gives its port to no one else while the test holds
        // it. A port freed first is one the listener below can be given.
        let held = tokio::net::TcpSocket::new_v4().unwrap();
        held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let refused = held.local_addr().unwrap();
        let open = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let answering = open.local_addr().unwrap();
        assert_ne!(refused, answering);
        let tcp = connect(&[refused, answering])
            .await
            .expect("the second address");
        assert_eq!(tcp.peer_addr().unwrap(), answering);
        assert!(matches!(
            connect(&[refused]).await,
            Err(Failed::Io(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused
        ));
    }

    #[test]
    fn this_computer_and_its_network_are_never_asked() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "169.254.0.1",
            "100.64.0.1",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:192.168.1.1",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        assert!(public("93.184.215.14".parse().unwrap()));
        assert!(public(
            "2606:2800:21f:cb07:6820:80da:af6b:8b2c".parse().unwrap()
        ));
    }
}
