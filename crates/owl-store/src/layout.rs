//! The names of what a store's folder holds.

/// The store's database under its folder: readers open it (the link's
/// welcome gives its path).
pub const DATABASE: &str = "store.sqlite";
// The store's other files under its folder.
pub(crate) const BLOBS: &str = "blobs";
pub(crate) const TMP: &str = "tmp";
