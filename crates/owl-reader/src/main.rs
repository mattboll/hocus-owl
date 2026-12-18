//! hocus-owl-reader: draws mail bodies for the window, on its standard
//! input and output (`owl_reader::protocol`). Started by the window only;
//! it confines itself first (owl-confine): it reads nothing but its input
//! and fonts, and has no network and no socket.

/// The version every program of hocus-owl says: `OWL_VERSION` when the
/// build has it, else Cargo's (as `owl_link::VERSION`, which this program
/// does not link).
const VERSION: &str = match option_env!("OWL_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

fn main() -> std::process::ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("hocus-owl-reader {VERSION}");
        return std::process::ExitCode::SUCCESS;
    }
    if std::env::args().nth(1).as_deref() == Some(owl_confine::PROBE) {
        return owl_reader::engine::probe(std::env::args().skip(2));
    }
    owl_reader::engine::serve()
}
