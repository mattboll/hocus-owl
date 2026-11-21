//! hocus-owl-spike-render-view PAGE.html [light|dark]
//!
//! The reader (spikes/render, bin `reader`) runs as a separate process in a
//! network namespace of its own; this window shows its pixels, sends it
//! clicks and drags, and draws what the client owns outside the mail: the
//! status line with a link's real target, and what was copied. Each event is
//! printed as a JSON line on stdout for the test script.
use iced::widget::{column, container, image, mouse_area, text};
use iced::{window, Element, Length, Point, Subscription, Task};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;

struct Reader {
    tx: ChildStdin,
    rx: BufReader<ChildStdout>,
}

impl Reader {
    fn ask(&mut self, line: &str) -> String {
        writeln!(self.tx, "{line}").unwrap();
        self.tx.flush().unwrap();
        let mut s = String::new();
        self.rx.read_line(&mut s).unwrap();
        s.trim_end().to_string()
    }
    fn frame(&mut self, header: &str) -> (u32, u32, Vec<u8>, String) {
        let p: Vec<&str> = header.split_whitespace().collect();
        let (w, h): (u32, u32) = (p[1].parse().unwrap(), p[2].parse().unwrap());
        let mut buf = vec![0u8; (w * h * 4) as usize];
        self.rx.read_exact(&mut buf).unwrap();
        (w, h, buf, p[3..].join(" "))
    }
}

struct View {
    reader: Reader,
    img: image::Handle,
    size: (u32, u32),
    status: String,
    at: Point,
    down: Option<Point>,
    t0: Instant,
    first_shown: bool,
}

#[derive(Debug, Clone)]
enum Msg {
    Move(Point),
    Press,
    Release,
    Frame(Instant),
}

fn event(kind: &str, rest: &str) {
    println!("{{\"event\":\"{kind}\",{rest}}}");
}

fn boot() -> (View, Task<Msg>) {
    let args: Vec<String> = std::env::args().collect();
    let page = args.get(1).expect("PAGE.html").clone();
    let theme = args.get(2).cloned().unwrap_or_else(|| "light".into());
    let reader_bin = std::env::var("READER").expect("READER: the reader binary");
    let t0 = Instant::now();
    let mut child = Command::new("unshare")
        .args(["-r", "-n", &reader_bin])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the reader");
    event("reader", &format!("\"pid\":{}", child.id()));
    let mut reader = Reader { tx: child.stdin.take().unwrap(), rx: BufReader::new(child.stdout.take().unwrap()) };
    let header = reader.ask(&format!("load {page} 656 {theme}"));
    let (w, h, rgba, times) = reader.frame(&header);
    let got = t0.elapsed().as_secs_f64() * 1e3;
    let p: Vec<&str> = times.split_whitespace().collect();
    event("frame", &format!("\"w\":{w},\"h\":{h},\"parse_ms\":{},\"layout_ms\":{},\"paint_ms\":{},\"received_ms\":{got:.1}", p[0], p[1], p[2]));
    let v = View {
        reader,
        img: image::Handle::from_rgba(w, h, rgba),
        size: (w, h),
        status: "Rien de sélectionné".into(),
        at: Point::ORIGIN,
        down: None,
        t0,
        first_shown: false,
    };
    (v, Task::none())
}

fn update(v: &mut View, m: Msg) -> Task<Msg> {
    match m {
        Msg::Move(p) => v.at = p,
        Msg::Press => v.down = Some(v.at),
        Msg::Release => {
            let Some(d) = v.down.take() else { return Task::none() };
            if (d.x - v.at.x).abs() + (d.y - v.at.y).abs() < 4.0 {
                let r = v.reader.ask(&format!("click {} {}", v.at.x, v.at.y));
                if let Some(href) = r.strip_prefix("link ") {
                    v.status = format!("Lien vers {href} · Entrée pour ouvrir");
                    event("link", &format!("\"href\":\"{href}\""));
                }
            } else {
                let r = v.reader.ask(&format!("select {} {} {} {}", d.x, d.y, v.at.x, v.at.y));
                let txt = r.strip_prefix("text ").unwrap_or("").to_string();
                let header = { let mut s = String::new(); v.reader.rx.read_line(&mut s).unwrap(); s };
                let (w, h, rgba, _) = v.reader.frame(header.trim_end());
                v.img = image::Handle::from_rgba(w, h, rgba);
                v.size = (w, h);
                v.status = format!("Copié : « {txt} »");
                event("copied", &format!("\"text\":\"{}\"", txt.replace('"', "\\\"")));
                return iced::clipboard::write(txt.replace("\\n", "\n"));
            }
        }
        Msg::Frame(_) => {
            if !v.first_shown {
                v.first_shown = true;
                event("shown", &format!("\"ms\":{:.1}", v.t0.elapsed().as_secs_f64() * 1e3));
            }
        }
    }
    Task::none()
}

fn view(v: &View) -> Element<'_, Msg> {
    // The status line is the client's own: the mail cannot draw over it.
    let status = container(text(&v.status).size(14)).padding([9, 12]).height(36).width(Length::Fill);
    let mail = mouse_area(
        image(v.img.clone())
            .width(Length::Fixed(v.size.0 as f32))
            .height(Length::Fixed(v.size.1 as f32))
            .filter_method(image::FilterMethod::Nearest),
    )
    .on_move(Msg::Move)
    .on_press(Msg::Press)
    .on_release(Msg::Release);
    column![status, mail].into()
}

fn subscription(v: &View) -> Subscription<Msg> {
    if v.first_shown { Subscription::none() } else { window::frames().map(Msg::Frame) }
}

fn main() -> iced::Result {
    iced::application(boot, update, view)
        .subscription(subscription)
        .window_size((700.0, 900.0))
        .title("hocus-owl reader spike")
        .run()
}
