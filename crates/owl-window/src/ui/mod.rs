//! The window's kit (window-reading.md, section 3; decision 0001), as
//! Hocuspanda's shell builds its own: iced's stock widgets styled at the
//! mockup's sizes, and a few components of ours shared by every surface.
//! A component takes the [`Look`](crate::theme::Look) (the scheme's
//! tokens and the account's accent) and gives an `Element`; none draws
//! by hand what a stock widget draws.

pub mod avatar;
pub mod banner;
pub mod button;
pub mod chip;
pub mod choice;
pub mod facts;
pub mod field;
pub mod icon;
pub mod line;
pub mod link;
pub mod note;
pub mod pill;
pub mod seg;
pub mod sheet;
pub mod spinner;
pub mod swatches;
pub mod text;

pub use avatar::avatar;
pub use banner::{Tone, banner};
pub use button::{button, key};
pub use chip::{chip, part};
pub use choice::{choice, choices};
pub use facts::{fact, facts};
pub use field::field;
pub use icon::{Icon, icon};
pub use line::line;
pub use link::link;
pub use note::note;
pub use pill::pill;
pub use seg::seg;
pub use sheet::{paragraph, sheet};
pub use spinner::spinner;
pub use swatches::swatches;
pub use text::text;
