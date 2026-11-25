//! The connection under lettre: TCP, TLS from the first byte, and the
//! guard on everything written and read.

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, ready};

use lettre::transport::smtp::client::AsyncTokioStream;
use owl_net::Heard;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

use crate::guard::Guard;

/// The guard, shared between the stream lettre owns and the session that
/// asks it what happened.
#[derive(Debug, Clone)]
pub(crate) struct Shared(Arc<Mutex<Guard>>);

impl Shared {
    pub(crate) fn new(guard: Guard) -> Shared {
        Shared(Arc::new(Mutex::new(guard)))
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Guard> {
        // A panic elsewhere leaves a guard still worth asking.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What lettre reads and writes through.
pub(crate) struct Guarded {
    inner: Box<TlsStream<TcpStream>>,
    guard: Shared,
    /// Checked bytes, waiting for the socket.
    out: Vec<u8>,
    progress: Heard,
}

impl Guarded {
    pub(crate) fn new(inner: TlsStream<TcpStream>, guard: Shared, progress: Heard) -> Guarded {
        Guarded {
            inner: Box::new(inner),
            guard,
            out: Vec::new(),
            progress,
        }
    }

    fn poll_drain(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while !self.out.is_empty() {
            let n = ready!(Pin::new(self.inner.as_mut()).poll_write(cx, &self.out))?;
            if n == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.out.drain(..n);
            self.progress.mark();
        }
        Poll::Ready(Ok(()))
    }
}

impl fmt::Debug for Guarded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Guarded")
            .field("refusal", &self.guard.lock().refusal())
            .finish_non_exhaustive()
    }
}

impl AsyncTokioStream for Guarded {
    fn peer_addr(&self) -> io::Result<SocketAddr> {
        self.inner.get_ref().0.peer_addr()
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
        ready!(Pin::new(this.inner.as_mut()).poll_read(cx, buf))?;
        let read = &buf.filled()[before..];
        if !read.is_empty() {
            this.progress.mark();
            this.guard.lock().read(read);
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
        const OUT_HIGH: usize = 64 * 1024;
        if this.out.len() >= OUT_HIGH {
            ready!(this.poll_drain(cx))?;
        }
        let checked = this.guard.lock().write(buf);
        match checked {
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
        Pin::new(this.inner.as_mut()).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.guard.lock().refusal().is_none() {
            ready!(this.poll_drain(cx))?;
        }
        Pin::new(this.inner.as_mut()).poll_shutdown(cx)
    }
}
