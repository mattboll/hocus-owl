//! The local socket between hocus-owl's programs and its background
//! process (foundations.md, section 5): the protocol's messages, JSON
//! lines of at most 1 MiB, the handshake and its protocol number, a client
//! and a server half on tokio, the peer's user id checked. No business
//! logic: the background process's [`Handler`] answers; nothing here knows
//! SQLite.

pub mod client;
mod frame;
pub mod message;
pub mod server;

pub use client::{CallError, Client, LinkError};
pub use frame::{Read, read_line, write_line};
pub use message::{
    AccountStatus, AddAccountAnswer, Answer, AppPassword, CheckAnswer, ClientLine, CopyFacts,
    Event, GestureAnswer, Hello, MAX_LINE, PROTOCOL, Problem, QuotaFacts, Request, ServerLine,
    StartCopyAnswer, StatusAnswer, StoreAt, SubscribeAnswer, UndoAnswer, Unread, VERSION, Welcome,
    answer_as, code,
};
pub use server::{Handler, Peer, Server};
