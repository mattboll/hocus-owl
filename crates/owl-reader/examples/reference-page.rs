//! `reference-page MAIL WIDTH`: the page Blitz is given for the HTML mail
//! in the file MAIL, for a body WIDTH px wide, on standard output; what
//! `tests/reference/measure.py` has a browser lay out
//! (docs/dev/reference.md, "The reader's reference mails").

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [mail, width] = args.as_slice() else {
        eprintln!("usage: reference-page MAIL WIDTH");
        return ExitCode::from(2);
    };
    let Ok(width) = width.parse::<u32>() else {
        eprintln!("reference-page: WIDTH is a number of pixels: {width}");
        return ExitCode::from(2);
    };
    match std::fs::read_to_string(mail) {
        Ok(html) => {
            print!("{}", owl_reader::engine::reference_page(&html, width));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("reference-page: {mail}: {e}");
            ExitCode::FAILURE
        }
    }
}
