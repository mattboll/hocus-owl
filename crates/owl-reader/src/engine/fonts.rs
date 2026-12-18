//! The engine's fonts: the system's (the only files the reader opens, the
//! only folders its confinement leaves it, [`READ_ONLY`]), ours,
//! and metric-compatible aliases (spike 4): a mail's Arial and Helvetica are
//! drawn in Liberation Sans, else in our sans, never in whatever is wider.
//! Built once at start, before the first mail; each mail clones it.

use blitz_dom::FontContext;
use parley::fontique::{
    Blob, Collection, CollectionOptions, FamilyId, FontInfoOverride, GenericFamily, SourceCache,
};
use std::sync::Arc;

use crate::fonts::{LITERATA_ITALIC, LITERATA_REGULAR, MANROPE_BOLD, MANROPE_REGULAR};

/// The families mails name that Liberation Sans stands in for. fontique
/// finds a family by its own name only, without fontconfig's aliases: a
/// system stack (`-apple-system, BlinkMacSystemFont, Segoe UI, Helvetica,
/// Arial, sans-serif`) passes its first three, which Blitz maps on Apple
/// systems only, and lands here on Helvetica (#216). fontconfig gives it
/// Nimbus Sans, of the same metrics, which Vello draws softer.
const ALIASED: [&str; 3] = ["Arial", "Helvetica", "Helvetica Neue"];

/// What fontconfig reads, read-only: its configuration (whose `conf.d`
/// links into `/usr/share/fontconfig`), the system's fonts and their
/// cache. A user's own fonts live in the home folder: the reader does not
/// see them, nor a link from these folders to elsewhere.
pub const READ_ONLY: &[&str] = &[
    "/etc/fonts",
    "/usr/share/fontconfig",
    "/usr/share/fonts",
    "/usr/local/share/fonts",
    "/var/cache/fontconfig",
];

/// For the confinement probe: `system_fonts FAMILIES LOADED`, the system
/// families fontconfig lists and how many of them have a face that loads.
pub fn probe() -> String {
    let mut source_cache = SourceCache::new_shared();
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    let names: Vec<String> = collection.family_names().map(str::to_owned).collect();
    let loaded = names
        .iter()
        .filter(|name| {
            collection.family_by_name(name).is_some_and(|family| {
                family
                    .fonts()
                    .iter()
                    .any(|font| font.load(Some(&mut source_cache)).is_some())
            })
        })
        .count();
    format!("system_fonts {} {loaded}", names.len())
}

fn blob(bytes: &'static [u8]) -> Blob<u8> {
    Blob::new(Arc::new(bytes))
}

pub fn context() -> FontContext {
    let mut source_cache = SourceCache::new_shared();
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    // Blitz's list markers.
    collection.register_fonts(blob(blitz_dom::BULLET_FONT), None);
    let register = |collection: &mut Collection, bytes| -> Vec<FamilyId> {
        collection
            .register_fonts(blob(bytes), None)
            .into_iter()
            .map(|(family, _)| family)
            .collect()
    };
    let serif: Vec<FamilyId> = [LITERATA_REGULAR, LITERATA_ITALIC]
        .into_iter()
        .flat_map(|b| register(&mut collection, b))
        .collect();
    let sans: Vec<FamilyId> = [MANROPE_REGULAR, MANROPE_BOLD]
        .into_iter()
        .flat_map(|b| register(&mut collection, b))
        .collect();

    // Liberation Sans's faces as the system has them, else ours.
    let liberation: Vec<Blob<u8>> = collection
        .family_by_name("Liberation Sans")
        .map(|family| {
            family
                .fonts()
                .iter()
                .filter_map(|font| font.load(Some(&mut source_cache)))
                .collect()
        })
        .unwrap_or_default();
    let faces = if liberation.is_empty() {
        vec![blob(MANROPE_REGULAR), blob(MANROPE_BOLD)]
    } else {
        liberation
    };
    for alias in ALIASED {
        for face in &faces {
            collection.register_fonts(
                face.clone(),
                Some(FontInfoOverride {
                    family_name: Some(alias),
                    ..Default::default()
                }),
            );
        }
    }

    // A system without fonts still draws text: ours close each generic,
    // after the system's own (setting a generic replaces what the system
    // gives it).
    let first = |list: &[FamilyId]| list.first().copied();
    for (generic, ours) in [
        (GenericFamily::Serif, first(&serif)),
        (GenericFamily::SansSerif, first(&sans)),
        (GenericFamily::SystemUi, first(&sans)),
    ] {
        let mut families: Vec<FamilyId> = collection.generic_families(generic).collect();
        families.extend(ours.filter(|o| !families.contains(o)));
        collection.set_generic_families(generic, families.into_iter());
    }
    FontContext {
        collection,
        source_cache,
    }
}
