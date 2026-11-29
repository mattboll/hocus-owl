//! Offers a formatted text on the clipboard as a browser does (text/html
//! with a plain alternative) and keeps serving it until another program
//! takes the clipboard or this one is stopped.
use arboard::SetExtLinux;

fn main() {
    let mut c = arboard::Clipboard::new().expect("clipboard");
    let html = "<div><b>Gras</b> et <u>souligné</u>, <span style=\"color:#E0382C\">rouge</span></div>";
    if let Err(e) = c.set().wait().html(html, Some("Gras et souligné, rouge")) {
        eprintln!("offer: {e}");
    }
}
