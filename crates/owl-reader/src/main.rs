//! hocus-owl-reader: draws mail bodies for the window, on its standard
//! input and output (`owl_reader::protocol`). Started by the window only;
//! it reads nothing but its input and fonts, and has no network.

fn main() -> std::process::ExitCode {
    owl_reader::engine::serve()
}
