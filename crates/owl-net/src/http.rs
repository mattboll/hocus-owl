//! A small HTTP/1.1 client (window-reading.md section 6, gmail-misses.md
//! section 1.4): the window's remote images (`get`) and the background
//! process's one-click unsubscribe (`post_one_click`). No cookie, no
//! Referer, nothing that names the user or the mail; 10 MB and 15 s at
//! most; never an address of this computer or its network, but the one a
//! test stands in with ([`Reach::standing_in`]).

use std::fmt;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use rustls::ClientConfig;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use url::{Host, Url};

/// The most a body may hold.
pub const MOST_BYTES: usize = 10 << 20;
/// The most a request may take, connecting included.
pub const MOST_TIME: Duration = Duration::from_secs(15);
/// The redirections an image follows (a POST follows none, RFC 8058).
const REDIRECTS: usize = 6;
/// One address's connection.
const CONNECT_TIME: Duration = Duration::from_secs(5);
/// The most a response's head may hold.
const MOST_HEAD: usize = 32 << 10;
const USER_AGENT: &str = "Mozilla/5.0 (compatible; hocus-owl)";
/// The image types the reader decodes.
const ACCEPT: &str = "image/webp,image/png,image/jpeg,image/gif,*/*;q=0.5";
/// RFC 8058's one body.
pub const ONE_CLICK: &str = "List-Unsubscribe=One-Click";

/// Where requests go: the Internet, with the system's certificates; or,
/// in tests, one address of this computer trusting one certificate.
#[derive(Clone)]
pub struct Reach {
    tls: Option<Arc<ClientConfig>>,
    stand_in: Option<SocketAddr>,
}

impl Reach {
    pub fn internet() -> Reach {
        Reach {
            tls: None,
            stand_in: None,
        }
    }

    /// Every request goes to `address`, whatever its host, its TLS
    /// trusting `der` alone. Tests only: their server is on this computer.
    pub fn standing_in(address: SocketAddr, der: &[u8]) -> Reach {
        Reach {
            tls: crate::trusting(der),
            stand_in: Some(address),
        }
    }

    fn tls(&self) -> Option<Arc<ClientConfig>> {
        self.tls.clone().or_else(crate::system)
    }
}

/// `url`'s body, following a few redirections: `http` and `https`.
pub async fn get(url: &str, reach: &Reach) -> Result<Vec<u8>, HttpError> {
    let mut url = Url::parse(url).map_err(|_| HttpError::Address)?;
    for _ in 0..=REDIRECTS {
        match once(&url, Method::Get, reach).await? {
            Answer::Body(bytes) => return Ok(bytes),
            Answer::Moved(location) => {
                url = url.join(&location).map_err(|_| HttpError::Address)?;
            }
        }
    }
    Err(HttpError::Status(310))
}

/// RFC 8058's one-click: a POST of `List-Unsubscribe=One-Click` to an
/// `https` URL, once, no redirection followed; within [`MOST_TIME`].
pub async fn post_one_click(url: &str, reach: &Reach) -> Result<(), HttpError> {
    let url = Url::parse(url).map_err(|_| HttpError::Address)?;
    if url.scheme() != "https" {
        return Err(HttpError::Address);
    }
    match tokio::time::timeout(MOST_TIME, once(&url, Method::PostOneClick, reach)).await {
        Ok(Ok(Answer::Body(_))) => Ok(()),
        Ok(Ok(Answer::Moved(_))) => Err(HttpError::Redirected),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(HttpError::Io(std::io::ErrorKind::TimedOut.into())),
    }
}

#[derive(Clone, Copy)]
enum Method {
    Get,
    PostOneClick,
}

/// Why a request failed: never its address.
#[derive(Debug)]
pub enum HttpError {
    Address,
    Refused,
    Io(std::io::Error),
    /// The server's status, neither a success nor a redirection.
    Status(u16),
    /// A POST answered by a redirection (RFC 8058: never followed).
    Redirected,
    TooLarge,
    Response,
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HttpError::Address => f.write_str("not an http(s) address"),
            HttpError::Refused => f.write_str("an address of this computer or its network"),
            HttpError::Io(e) => write!(f, "{e}"),
            HttpError::Status(code) => write!(f, "the server answered {code}"),
            HttpError::Redirected => f.write_str("a redirection"),
            HttpError::TooLarge => f.write_str("more than 10 MB"),
            HttpError::Response => f.write_str("an answer that does not read"),
        }
    }
}

impl From<std::io::Error> for HttpError {
    fn from(e: std::io::Error) -> HttpError {
        HttpError::Io(e)
    }
}

enum Answer {
    Body(Vec<u8>),
    Moved(String),
}

async fn once(url: &Url, method: Method, reach: &Reach) -> Result<Answer, HttpError> {
    let tls = match url.scheme() {
        "https" => true,
        "http" => false,
        _ => return Err(HttpError::Address),
    };
    let host = match url.host() {
        Some(Host::Domain(d)) => d.to_owned(),
        Some(Host::Ipv4(ip)) => ip.to_string(),
        Some(Host::Ipv6(ip)) => ip.to_string(),
        None => return Err(HttpError::Address),
    };
    let port = url.port_or_known_default().ok_or(HttpError::Address)?;
    let addresses: Vec<_> = match reach.stand_in {
        Some(_) => Vec::new(),
        None => tokio::net::lookup_host((host.as_str(), port))
            .await?
            .collect(),
    };
    let public: Vec<SocketAddr> = match reach.stand_in {
        Some(address) => vec![address],
        None => addresses.into_iter().filter(|a| public(a.ip())).collect(),
    };
    if public.is_empty() {
        return Err(HttpError::Refused);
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
    let request = match method {
        Method::Get => format!(
            "GET {target} HTTP/1.1\r\nHost: {host_field}\r\nUser-Agent: {USER_AGENT}\r\n\
             Accept: {ACCEPT}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
        ),
        // RFC 8058 section 3.1: the one body, urlencoded (a MAY), and
        // nothing that carries context.
        Method::PostOneClick => format!(
            "POST {target} HTTP/1.1\r\nHost: {host_field}\r\nUser-Agent: {USER_AGENT}\r\n\
             Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\
             Accept-Encoding: identity\r\nConnection: close\r\n\r\n{ONE_CLICK}",
            ONE_CLICK.len()
        ),
    };
    if tls {
        let name = ServerName::try_from(host.clone()).map_err(|_| HttpError::Address)?;
        let config = reach.tls().ok_or(HttpError::Refused)?;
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
async fn connect(addresses: &[SocketAddr]) -> Result<TcpStream, HttpError> {
    let mut why = HttpError::Refused;
    for address in addresses {
        match tokio::time::timeout(CONNECT_TIME, TcpStream::connect(address)).await {
            Ok(Ok(tcp)) => return Ok(tcp),
            Ok(Err(e)) => why = HttpError::Io(e),
            Err(_) => why = HttpError::Io(std::io::ErrorKind::TimedOut.into()),
        }
    }
    Err(why)
}

async fn exchange(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    request: &str,
) -> Result<Answer, HttpError> {
    stream.write_all(request.as_bytes()).await?;
    stream.flush().await?;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 16 << 10];
    loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(chunk.get(..n).unwrap_or_default());
        if bytes.len() > MOST_BYTES + MOST_HEAD {
            return Err(HttpError::TooLarge);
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
fn head(bytes: &[u8]) -> Result<Option<Head>, HttpError> {
    let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else {
        return if bytes.len() > MOST_HEAD {
            Err(HttpError::Response)
        } else {
            Ok(None)
        };
    };
    if end > MOST_HEAD {
        return Err(HttpError::Response);
    }
    let head = std::str::from_utf8(bytes.get(..end).ok_or(HttpError::Response)?)
        .map_err(|_| HttpError::Response)?;
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or(HttpError::Response)?;
    let mut out = Head {
        status,
        length: None,
        chunked: false,
        location: None,
        body: end + 4,
    };
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Err(HttpError::Response);
        };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => {
                out.length = Some(value.parse::<usize>().map_err(|_| HttpError::Response)?);
            }
            "transfer-encoding" => out.chunked = value.to_ascii_lowercase().contains("chunked"),
            "location" => out.location = Some(value.to_owned()),
            _ => {}
        }
    }
    if out.length.is_some_and(|l| l > MOST_BYTES) {
        return Err(HttpError::TooLarge);
    }
    Ok(Some(out))
}

/// Whether `bytes` hold a whole response: its head, and its body to the
/// length it gave or to its last chunk.
fn whole(bytes: &[u8]) -> Result<bool, HttpError> {
    let Some(head) = head(bytes)? else {
        return Ok(false);
    };
    let body = bytes.get(head.body..).ok_or(HttpError::Response)?;
    Ok(if head.chunked {
        body.ends_with(b"0\r\n\r\n") && unchunk(body).is_ok()
    } else if let Some(length) = head.length {
        body.len() >= length
    } else {
        matches!(head.status, 204 | 304)
    })
}

/// A whole HTTP/1.1 response, read to its end.
fn answer(bytes: &[u8]) -> Result<Answer, HttpError> {
    let Head {
        status,
        length,
        chunked,
        location,
        body,
    } = head(bytes)?.ok_or(HttpError::Response)?;
    let body = bytes.get(body..).ok_or(HttpError::Response)?;
    match status {
        200 => {}
        301 | 302 | 303 | 307 | 308 => {
            return location.map(Answer::Moved).ok_or(HttpError::Response);
        }
        other => return Err(HttpError::Status(other)),
    }
    let body = if chunked {
        unchunk(body)?
    } else {
        match length {
            Some(length) => body.get(..length).ok_or(HttpError::Response)?.to_vec(),
            None => body.to_vec(),
        }
    };
    if body.len() > MOST_BYTES {
        return Err(HttpError::TooLarge);
    }
    Ok(Answer::Body(body))
}

/// A chunked body's bytes (RFC 9112, 7.1), its extensions and trailers
/// left.
fn unchunk(mut body: &[u8]) -> Result<Vec<u8>, HttpError> {
    let mut out = Vec::new();
    loop {
        let line_end = body
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or(HttpError::Response)?;
        let line = std::str::from_utf8(body.get(..line_end).ok_or(HttpError::Response)?)
            .map_err(|_| HttpError::Response)?;
        let size = line.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size, 16).map_err(|_| HttpError::Response)?;
        body = body.get(line_end + 2..).ok_or(HttpError::Response)?;
        if size == 0 {
            return Ok(out);
        }
        if out.len() + size > MOST_BYTES {
            return Err(HttpError::TooLarge);
        }
        out.extend_from_slice(body.get(..size).ok_or(HttpError::Response)?);
        body = body.get(size + 2..).ok_or(HttpError::Response)?;
    }
}

// The ranges below are those of IANA's IPv4 and IPv6 Special-Purpose
// Address Registries whose "Globally Reachable" is not True (read on
// 2026-12-19: the IPv4 one last updated 2026-12-08, the IPv6 one
// 2025-10-09), with what the standard library's stable methods leave out.
// A block refused whole holds a few anycast services marked reachable
// (PCP, TURN, AMT, AS112, ORCHIDv2 in 192.0.0.0/24 and 2001::/23): none
// of them serves a mail's image.

/// The IPv4 blocks `Ipv4Addr`'s stable methods do not know.
const RESERVED_V4: [([u8; 4], u32); 6] = [
    ([0, 0, 0, 0], 8),      // "This network" (RFC 791)
    ([100, 64, 0, 0], 10),  // Shared Address Space (RFC 6598)
    ([192, 0, 0, 0], 24),   // IETF Protocol Assignments (RFC 6890)
    ([192, 88, 99, 0], 24), // deprecated 6to4 relay anycast (RFC 7526)
    ([198, 18, 0, 0], 15),  // Benchmarking (RFC 2544)
    ([240, 0, 0, 0], 4),    // Reserved (RFC 1112), limited broadcast within
];

/// The IPv6 blocks `Ipv6Addr`'s stable methods do not know.
const RESERVED_V6: [([u16; 8], u32); 7] = [
    ([0x64, 0xff9b, 1, 0, 0, 0, 0, 0], 48), // local-use translation (RFC 8215)
    ([0x100, 0, 0, 0, 0, 0, 0, 0], 63),     // discard-only and dummy (RFC 6666, 9780)
    ([0x2001, 0, 0, 0, 0, 0, 0, 0], 23),    // IETF assignments, Teredo, benchmarking
    ([0x2001, 0xdb8, 0, 0, 0, 0, 0, 0], 32), // Documentation (RFC 3849)
    ([0x3fff, 0, 0, 0, 0, 0, 0, 0], 20),    // Documentation (RFC 9637)
    ([0x5f00, 0, 0, 0, 0, 0, 0, 0], 16),    // SRv6 SIDs (RFC 9602)
    ([0xfec0, 0, 0, 0, 0, 0, 0, 0], 10),    // deprecated site-local (RFC 3879)
];

/// An address on the Internet: never this computer, its network, or a
/// mail's way to reach them.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let bits = v4.to_bits();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || RESERVED_V4
                    .iter()
                    .any(|&(net, len)| within(bits, u32::from_be_bytes(net), len)))
        }
        IpAddr::V6(v6) => {
            let bits = v6.to_bits();
            let s = v6.segments();
            if v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || RESERVED_V6
                    .iter()
                    .any(|&(net, len)| within(bits, Ipv6Addr::from(net).to_bits(), len))
            {
                return false;
            }
            // An address carrying an IPv4 one reaches it: IPv4-mapped and
            // -compatible (::/96), NAT64's well-known prefix (64:ff9b::/96,
            // how an IPv6-only network reaches an IPv4 host) and 6to4
            // (2002::/16).
            let low = (u32::from(s[6]) << 16) | u32::from(s[7]);
            let carried = if s[..6] == [0; 6]
                || s[..6] == [0, 0, 0, 0, 0, 0xffff]
                || s[..6] == [0x64, 0xff9b, 0, 0, 0, 0]
            {
                Some(low)
            } else if s[0] == 0x2002 {
                Some((u32::from(s[1]) << 16) | u32::from(s[2]))
            } else {
                None
            };
            carried.is_none_or(|v4| public(IpAddr::V4(v4.into())))
        }
    }
}

/// Whether `bits` lies in the block of `net`'s first `len` bits.
fn within<T>(bits: T, net: T, len: u32) -> bool
where
    T: Copy + PartialEq + std::ops::Shr<u32, Output = T>,
{
    let width = std::mem::size_of::<T>() as u32 * 8;
    bits >> (width - len) == net >> (width - len)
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
            Err(HttpError::Status(404))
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
        assert!(matches!(whole(big.as_bytes()), Err(HttpError::TooLarge)));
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
            Err(HttpError::Io(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused
        ));
    }

    #[test]
    fn this_computer_and_its_network_are_never_asked() {
        // One row a range: addresses inside, refused; one just outside,
        // accepted, where an ordinary address lies there.
        let rows: &[(&str, &[&str], Option<&str>)] = &[
            (
                "0.0.0.0/8",
                &["0.0.0.0", "0.1.2.3", "0.255.255.255"],
                Some("1.0.0.0"),
            ),
            (
                "10.0.0.0/8",
                &["10.0.0.0", "10.255.255.255"],
                Some("11.0.0.0"),
            ),
            (
                "100.64.0.0/10",
                &["100.64.0.1", "100.127.255.255"],
                Some("100.128.0.0"),
            ),
            (
                "127.0.0.0/8",
                &["127.0.0.1", "127.255.255.255"],
                Some("128.0.0.0"),
            ),
            (
                "169.254.0.0/16",
                &["169.254.0.1", "169.254.255.255"],
                Some("169.255.0.0"),
            ),
            (
                "172.16.0.0/12",
                &["172.16.0.1", "172.31.255.255"],
                Some("172.32.0.0"),
            ),
            (
                "192.0.0.0/24",
                &["192.0.0.8", "192.0.0.9", "192.0.0.170"],
                Some("192.0.1.0"),
            ),
            ("192.0.2.0/24", &["192.0.2.1"], Some("192.0.3.0")),
            ("192.88.99.0/24", &["192.88.99.2"], Some("192.88.100.0")),
            (
                "192.168.0.0/16",
                &["192.168.1.1", "192.168.255.255"],
                Some("192.169.0.0"),
            ),
            (
                "198.18.0.0/15",
                &["198.18.0.1", "198.19.255.255"],
                Some("198.20.0.0"),
            ),
            ("198.51.100.0/24", &["198.51.100.7"], Some("198.51.101.0")),
            ("203.0.113.0/24", &["203.0.113.7"], Some("203.0.114.0")),
            (
                "224.0.0.0/4",
                &["224.0.0.1", "239.255.255.255"],
                Some("223.255.255.255"),
            ),
            (
                "240.0.0.0/4",
                &["240.0.0.1", "254.1.2.3", "255.255.255.255"],
                None,
            ),
            ("::1/128", &["::1"], None),
            ("::/128", &["::"], None),
            (
                "::ffff:0:0/96",
                &["::ffff:127.0.0.1", "::ffff:10.0.0.1"],
                Some("::ffff:93.184.215.14"),
            ),
            (
                "::/96",
                &["::10.0.0.1", "::0.0.0.2", "::240.0.0.1"],
                Some("::93.184.215.14"),
            ),
            (
                "64:ff9b::/96",
                &[
                    "64:ff9b::127.0.0.1",
                    "64:ff9b::192.168.1.1",
                    "64:ff9b::100.64.0.1",
                ],
                Some("64:ff9b::93.184.215.14"),
            ),
            (
                "64:ff9b:1::/48",
                &["64:ff9b:1::1", "64:ff9b:1:ffff::8.8.8.8"],
                Some("64:ff9b:2::1"),
            ),
            ("100::/64", &["100::1"], None),
            ("100:0:0:1::/64", &["100:0:0:1::1"], Some("100:0:0:2::1")),
            (
                "2001::/32 Teredo",
                &["2001::1", "2001:0:4136:e378:8000:63bf:3fff:fdd2"],
                None,
            ),
            (
                "2001::/23",
                &["2001:1::1", "2001:3::1", "2001:20::1", "2001:1ff::1"],
                Some("2001:200::1"),
            ),
            ("2001:2::/48", &["2001:2::1"], None),
            (
                "2001:db8::/32",
                &["2001:db8::1", "2001:db8:ffff::1"],
                Some("2001:db9::1"),
            ),
            (
                "2002::/16",
                &["2002:c0a8:101::1", "2002:7f00:1::1", "2002::1"],
                Some("2002:5db8:d70e::1"),
            ),
            (
                "3fff::/20",
                &["3fff::1", "3fff:fff::1"],
                Some("3fff:1000::1"),
            ),
            ("5f00::/16", &["5f00::1", "5f00:ffff::1"], Some("5f01::1")),
            (
                "fc00::/7",
                &["fc00::1", "fd00::1", "fdff::1"],
                Some("fbff::1"),
            ),
            ("fe80::/10", &["fe80::1", "febf::1"], None),
            ("fec0::/10", &["fec0::1", "feff::1"], None),
            ("ff00::/8", &["ff02::1", "ff0e::1"], None),
        ];
        for (range, inside, outside) in rows {
            for ip in *inside {
                assert!(!public(ip.parse().unwrap()), "{ip} in {range}");
            }
            if let Some(ip) = outside {
                assert!(public(ip.parse().unwrap()), "{ip} outside {range}");
            }
        }
        assert!(public("93.184.215.14".parse().unwrap()));
        assert!(public(
            "2606:2800:21f:cb07:6820:80da:af6b:8b2c".parse().unwrap()
        ));
    }
}
