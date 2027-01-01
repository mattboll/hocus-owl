//! The extractor confined (decision 0003, "The workers' confinement"): no
//! file of the home folder, no socket, whatever layer the machine gives it,
//! and a root holding the time-zone database only (decision 0003).

use owl_bench::{Confine, probe_confinement};
use owl_confine::Layer;

#[test]
fn the_extractor_reads_no_file_and_reaches_no_socket() {
    let probe = probe_confinement(owl_extract::PROGRAM, Confine::AsServing);
    if probe.layer == Layer::EmptyRoot {
        // `/usr/share/zoneinfo`, `/usr/share/lib/zoneinfo`, `/etc/zoneinfo`.
        assert!(
            probe.root().iter().all(|e| ["usr", "etc"].contains(e)),
            "its root holds {:?}",
            probe.root()
        );
    }
}

#[test]
fn its_fallback_holds_the_same_promises() {
    probe_confinement(owl_extract::PROGRAM, Confine::Fallback);
}
