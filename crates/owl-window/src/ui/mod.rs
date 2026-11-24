//! The window's kit (window-reading.md, section 3; decision 0001), as
//! Hocuspanda's shell builds its own: iced's stock widgets styled at the
//! mockup's sizes, and a few components of ours shared by every surface.
//! A component takes the [`Look`](crate::theme::Look) (the scheme's
//! tokens and the account's accent) and gives an `Element`; none draws
//! by hand what a stock widget draws.

pub mod anchored;
pub mod attachment;
pub mod avatar;
pub mod banner;
pub mod batch;
pub mod button;
pub mod calendar;
pub mod checkbox;
pub mod chip;
pub mod choice;
pub mod composer;
pub mod copy_panel;
pub mod day_header;
pub mod facts;
pub mod field;
pub mod fold;
pub mod history;
pub mod icon;
pub mod line;
pub mod link;
pub mod message_head;
pub mod note;
pub mod pill;
pub mod place;
pub mod popover;
pub mod progress;
pub mod recipient_field;
pub mod room;
pub mod row;
pub mod seg;
pub mod sheet;
pub mod spinner;
pub mod status_line;
pub mod strip;
pub mod suspect;
pub mod swatches;
pub mod text;
pub mod tip;
pub mod toast;
pub mod tool_button;
pub mod virtual_list;

pub use anchored::anchored;
pub use attachment::attachment;
pub use avatar::avatar;
pub use banner::{Tone, banner};
pub use batch::batch;
pub use button::{button, key, tool};
pub use calendar::calendar;
pub use checkbox::{check_all, checkbox};
pub use chip::{chip, part};
pub use choice::{choice, choices};
pub use composer::composer;
pub use copy_panel::copy_panel;
pub use day_header::day_header;
pub use facts::{fact, facts};
pub use field::field;
pub use fold::{fold_end, fold_head, fold_mail};
pub use icon::{Icon, icon};
pub use line::line;
pub use link::link;
pub use message_head::message_head;
pub use note::note;
pub use pill::pill;
pub use place::place;
pub use popover::popover;
pub use recipient_field::recipient_field;
pub use room::room;
pub use row::conversation_row;
pub use seg::seg;
pub use sheet::{paragraph, sheet};
pub use spinner::spinner;
pub use status_line::status_line;
pub use strip::strip;
pub use suspect::suspect;
pub use swatches::swatches;
pub use text::text;
pub use tip::tip;
pub use toast::toast;
pub use tool_button::tool_button;
pub use virtual_list::{Heights, virtual_list};
