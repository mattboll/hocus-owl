//! The fonts hocus-owl bundles for the reader (SIL OFL 1.1; `fonts/`, each
//! with its notice and `SOURCE`): Literata draws plain mail; Manrope is the
//! sans a mail's Arial or Helvetica falls back to where the system has no
//! Liberation Sans. The window can load the same bytes.

pub const LITERATA_REGULAR: &[u8] = include_bytes!("../fonts/Literata-Regular.ttf");
pub const LITERATA_ITALIC: &[u8] = include_bytes!("../fonts/Literata-Italic.ttf");
pub const MANROPE_REGULAR: &[u8] = include_bytes!("../fonts/Manrope-Regular.ttf");
pub const MANROPE_BOLD: &[u8] = include_bytes!("../fonts/Manrope-Bold.ttf");
