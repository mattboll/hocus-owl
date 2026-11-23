//! The connection under the IMAP library: TCP with keepalive, TLS or
//! plaintext to loopback, and the wire guard on everything written.

use std::fmt;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

use crate::guard::{Guard, Refusal, Wire};

/// Bytes checked by the guard and not yet written: past this, writing
/// waits for the socket rather than buffering more.
const OUT_HIGH: usize = 64 * 1024;

pub(crate) enum Transport {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

/// When a connection last heard from its server, readable while its
/// session is busy: another task may judge it silent (#84).
#[derive(Debug, Clone)]
pub struct Heard {
    base: Instant,
    /// Nanoseconds from `base`.
    at: Arc<AtomicU64>,
}

impl Heard {
    fn new() -> Heard {
        Heard {
            base: Instant::now(),
            at: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Bytes came now.
    fn mark(&self) {
        let nanos = u64::try_from(self.base.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.at.store(nanos, Ordering::Relaxed);
    }

    /// When bytes last came from the server (or the connection began).
    pub fn last(&self) -> Instant {
        let since = Duration::from_nanos(self.at.load(Ordering::Relaxed));
        self.base.checked_add(since).unwrap_or(self.base)
    }
}

/// What the IMAP library reads and writes through.
pub struct Guarded {
    inner: Transport,
    guard: Guard,
    wire: Wire,
    /// Checked bytes, waiting for the socket.
    out: Vec<u8>,
    /// When bytes last came from the server: a long answer that keeps
    /// coming is not a dead link.
    heard: Heard,
    /// Bytes read on this connection: what a command cost, for the
    /// budget's ledger (copy.md section 6).
    received: u64,
}

impl Guarded {
    /// `guard` counts in `wire` too: the read-only one, or a gesture
    /// connection's.
    pub(crate) fn new(inner: Transport, guard: Guard, wire: Wire) -> Guarded {
        wire.opened();
        Guarded {
            inner,
            guard,
            wire,
            out: Vec::new(),
            heard: Heard::new(),
            received: 0,
        }
    }

    pub(crate) fn received(&self) -> u64 {
        self.received
    }

    pub(crate) fn last_read(&self) -> Instant {
        self.heard.last()
    }

    pub(crate) fn heard(&self) -> &Heard {
        &self.heard
    }

    pub(crate) fn refusal(&self) -> Option<&Refusal> {
        self.guard.refusal()
    }

    pub(crate) fn guard_mut(&mut self) -> &mut Guard {
        &mut self.guard
    }

    fn poll_drain(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while !self.out.is_empty() {
            let n = ready!(match &mut self.inner {
                Transport::Plain(s) => Pin::new(s).poll_write(cx, &self.out),
                Transport::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, &self.out),
            })?;
            if n == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.out.drain(..n);
        }
        Poll::Ready(Ok(()))
    }
}

impl Drop for Guarded {
    /// The socket closes with it.
    fn drop(&mut self) {
        self.wire.closed();
    }
}

impl fmt::Debug for Guarded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let transport = match self.inner {
            Transport::Plain(_) => "plain",
            Transport::Tls(_) => "tls",
        };
        f.debug_struct("Guarded")
            .field("transport", &transport)
            .field("refusal", &self.guard.refusal())
            .finish_non_exhaustive()
    }
}

impl AsyncRead for Guarded {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        ready!(match &mut this.inner {
            Transport::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Transport::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        })?;
        let read = buf.filled().len() - before;
        if read > 0 {
            this.heard.mark();
            this.received += read as u64;
            this.wire.received(read);
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Guarded {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.out.len() >= OUT_HIGH {
            ready!(this.poll_drain(cx))?;
        }
        match this.guard.write(buf) {
            Ok(checked) => {
                this.out.extend_from_slice(&checked);
                // Errors surface at the next write or flush.
                let _ = this.poll_drain(cx);
                Poll::Ready(Ok(buf.len()))
            }
            Err(refusal) => {
                // What was checked before goes no further either: the
                // connection is done.
                this.out.clear();
                Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("the wire guard refused {}", refusal.verb),
                )))
            }
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.poll_drain(cx))?;
        match &mut this.inner {
            Transport::Plain(s) => Pin::new(s).poll_flush(cx),
            Transport::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.guard.refusal().is_none() {
            ready!(this.poll_drain(cx))?;
        }
        match &mut this.inner {
            Transport::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Transport::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}
