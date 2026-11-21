//! Runs IMAP commands and prints the redacted transcript, with each
//! command's time.
//!
//!   probe --plain HOST:PORT USER PASS | --goa  -- "CMD" "CMD" …

use hocus_owl_spike_gmail::*;

fn main() -> Res<()> {
    let a: Vec<String> = std::env::args().collect();
    let cmds: Vec<String> = a.iter().skip_while(|x| *x != "--").skip(1).cloned().collect();
    let mut imap = if a.iter().any(|x| x == "--goa") {
        goa::imap()?
    } else {
        let i = a.iter().position(|x| x == "--plain").ok_or("--plain HOST:PORT USER PASS")?;
        let (h, p) = a[i + 1].split_once(':').ok_or("HOST:PORT")?;
        let mut c = Imap::connect_plain(h, p.parse()?)?;
        c.login(&a[i + 2], &a[i + 3])?;
        c
    };
    let quiet = std::env::var("OWL_QUIET").is_ok();
    for c in &cmds {
        let mark = imap.log.len();
        let t = std::time::Instant::now();
        let r = imap.cmd(c);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        if quiet {
            let n = r.as_ref().map(|(u, _)| u.len()).unwrap_or(0);
            println!("C: {c} → {n} untagged lines");
            if let Some(last) = imap.log.last() {
                println!("{last}");
            }
        } else {
            for l in &imap.log[mark..] {
                println!("{l}");
            }
        }
        println!("# {ms:.0} ms");
        r?;
    }
    Ok(())
}
