//! The reader in the window (window-reading.md, section 6; ticket 9),
//! through the simulator with the reader process running: nothing fetched
//! before a gesture, "toujours" only for a proven sender, a deceptive
//! link's sheet and the portal for a plain one, one check a line and both
//! the box and the chip, a program only saved and a save never over a
//! file, a killed reader's plain alternative, a header-only message copied
//! whole on its `changed`; the column following the pane up to 1100 px,
//! its body up to 840, a designed mail's page up to 800, text at its
//! measure (#173, opening.md section 6.4.1).

use std::sync::Arc;

use owl_link::{AccountRequest, AddAccount, Hello, Request, SettingsRequest, Speaker, SyncState};
use owl_reader::PointerKind;
use owl_store::{Audience, ConversationId};
use owl_types::LocalId;
use owl_window::Message;
use owl_window::desktop::Desktop;
use owl_window::list::{self, Opened, Spot};
use owl_window::reader::web::{FakeWeb, Web};
use owl_window::reader::{self, Body, Images, Key, Msg, PageEvent};
use owl_window::search;
use owl_window::stores::Store;
use owl_words::{Lang, reader as words};
use rustix::process::{Pid, Signal, kill_process};

use crate::common::{Bench, accounts, id, up_to_date, world_boot};
use crate::driven::{Driven, Recorder, noted, noting_desktop};

const FR: Lang = Lang::French;
const TRAVAIL: &str = "alex.martin@ondine.example";

/// A PNG of `w`×`h` in a warm gradient: what a remote image stands for.
pub fn picture(w: u32, h: u32) -> Vec<u8> {
    let image = image::RgbImage::from_fn(w, h, |x, y| {
        let t = (x + y) as f32 / (w + h) as f32;
        image::Rgb([255, (226.0 - 30.0 * t) as u8, (138.0 - 120.0 * t) as u8])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// The reader from `cargo programs`' build, programs that note what they
/// are given (no portal: what goes to the desktop starts them), a web
/// that notes what it is asked, Downloads in the sandbox.
pub fn reader_desktop(bench: &Bench) -> (Desktop, std::path::PathBuf, Arc<FakeWeb>) {
    reader_desktop_with(bench, FakeWeb::new(|_| Some(picture(120, 80))))
}

/// The same, with the test's own web.
fn reader_desktop_with(
    bench: &Bench,
    web: Arc<FakeWeb>,
) -> (Desktop, std::path::PathBuf, Arc<FakeWeb>) {
    let downloads = bench.sandbox.home().join("Téléchargements");
    std::fs::create_dir_all(&downloads).unwrap();
    let started = bench.sandbox.root().join("started");
    let desktop = Desktop {
        reader: owl_bench::ours(owl_reader::PROGRAM),
        web: Web::Fake(web.clone()),
        downloads: Some(downloads),
        ..noting_desktop(bench, &started)
    };
    (desktop, started, web)
}

pub struct Scene {
    pub bench: Bench,
    pub w: Driven,
    /// Where the noting programs note what the desktop was given.
    started: std::path::PathBuf,
    web: Arc<FakeWeb>,
    /// The mail seeded in Travail, by file name.
    pub mails: Vec<(String, LocalId)>,
    _daemon: Option<owl_bench::Helper>,
    recorder: Option<Recorder>,
}

/// Travail with the world's mail and the reader's fixtures, Benali's
/// stored by its header only; the window on it, with the background
/// process when `linked`.
pub async fn scene(linked: bool) -> Scene {
    scene_with(linked, FakeWeb::new(|_| Some(picture(120, 80))), None).await
}

/// The same, with Travail's long conversation (`world/travail-long`,
/// the mockup's S47) beside.
pub async fn scene_long() -> Scene {
    scene_with(
        false,
        FakeWeb::new(|_| Some(picture(120, 80))),
        Some("world/travail-long"),
    )
    .await
}

/// The same, with the bench's replies quoting their history
/// (`quotes`, the mockup's S48) beside.
pub async fn scene_quotes() -> Scene {
    scene_with(
        false,
        FakeWeb::new(|_| Some(picture(120, 80))),
        Some("quotes"),
    )
    .await
}

/// The same, with a folded mail whose one word for the find is hidden
/// text (`find-hidden`, #267).
pub async fn scene_find_hidden() -> Scene {
    scene_with(
        false,
        FakeWeb::new(|_| Some(picture(120, 80))),
        Some("find-hidden"),
    )
    .await
}

/// The same, the desktop's portals on `portal`, a bus of the test's
/// (the fake Print portal's, #268).
pub async fn scene_printing(portal: &str) -> Scene {
    scene_on(
        false,
        FakeWeb::new(|_| Some(picture(120, 80))),
        None,
        Some(portal.to_owned()),
    )
    .await
}

/// The same, with the test's own web.
async fn scene_with(linked: bool, web: Arc<FakeWeb>, folder: Option<&str>) -> Scene {
    scene_on(linked, web, folder, None).await
}

async fn scene_on(
    linked: bool,
    web: Arc<FakeWeb>,
    folder: Option<&str>,
    portal: Option<String>,
) -> Scene {
    let mut bench = Bench::new();
    bench.configure_world();
    let world = bench.seed_world("travail", TRAVAIL);
    let mut mails: Vec<(String, LocalId)> = owl_bench::fixture_messages("world/travail")
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .zip(world)
        .collect();
    mails.extend(bench.seed_reader("travail", TRAVAIL, &["inbox-25-benali.eml"]));
    if let Some(folder) = folder {
        let ids = bench.seed_folder("travail", TRAVAIL, folder, 3000);
        mails.extend(
            owl_bench::fixture_messages(folder)
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .zip(ids),
        );
    }
    let (mut desktop, started, web) = reader_desktop_with(&bench, web);
    desktop.portal = portal;
    let boot = world_boot(&bench, "travail", FR, desktop);
    let (daemon, recorder, mut w) = if linked {
        let daemon = bench.start_daemon().await;
        let recorder = Recorder::start(
            bench.sandbox.root().join("recorder.sock"),
            bench.paths.socket(),
        );
        let w = Driven::boot(&bench, Some(recorder.socket()), boot);
        (Some(daemon), Some(recorder), w)
    } else {
        let mut w = Driven::boot(&bench, None, boot);
        w.update(Message::Link(owl_window::link::LinkEvent::Event(Box::new(
            accounts("#8FB3FF"),
        ))));
        w.update(Message::Link(owl_window::link::LinkEvent::Event(Box::new(
            owl_link::Event::Sync {
                account: id("travail"),
                sync: Box::new(up_to_date()),
            },
        ))));
        (None, None, w)
    };
    w.until("Travail's inbox and a reader", |w| {
        !w.list().listing().entries.is_empty() && w.reader().pid().is_some()
    })
    .await;
    Scene {
        bench,
        w,
        started,
        web,
        mails,
        _daemon: daemon,
        recorder,
    }
}

impl Scene {
    pub fn mail(&self, file: &str) -> LocalId {
        self.mails
            .iter()
            .find(|(name, _)| name == file)
            .map(|(_, id)| *id)
            .unwrap_or_else(|| panic!("no {file}"))
    }

    fn store(&self) -> Store {
        self.w.window.store(&id("travail")).cloned().unwrap()
    }

    async fn conversation(&self, message: LocalId) -> ConversationId {
        self.store()
            .read(move |r| r.briefs(&[message], &Audience::User).unwrap())
            .await
            .unwrap()
            .first()
            .map(|b| b.conversation)
            .unwrap()
    }

    /// `file`'s conversation pressed in the list, and laid out by the
    /// reader (or as far as it goes).
    pub async fn open(&mut self, file: &str) {
        let message = self.mail(file);
        let conversation = self.conversation(message).await;
        self.w
            .update(Message::List(list::Message::Press(Spot::Conversation(
                conversation,
            ))));
        self.w
            .until(&format!("{file} read"), move |w| {
                w.reader().shown().is_some_and(|s| {
                    s.conversation == conversation
                        && s.mails
                            .iter()
                            .any(|m| m.read.id == message && settled(&m.body))
                })
            })
            .await;
    }

    fn body(&self, message: LocalId) -> &Body {
        &self
            .w
            .window
            .reader()
            .shown()
            .and_then(|s| s.mails.iter().find(|m| m.read.id == message))
            .unwrap()
            .body
    }
}

/// Read, and laid out when it is drawn.
pub fn settled(body: &Body) -> bool {
    match body {
        Body::Waiting => false,
        Body::Read { doc: Some(doc), .. } => doc.laid.is_some(),
        Body::Read { content, .. } => content.display.encrypted,
        _ => true,
    }
}

pub fn mail_of(w: &owl_window::Window, message: LocalId) -> Option<&reader::Mail> {
    w.reader()
        .shown()?
        .mails
        .iter()
        .find(|m| m.read.id == message)
}

fn laid_with_images(w: &owl_window::Window, message: LocalId) -> bool {
    mail_of(w, message).is_some_and(|m| {
        matches!(&m.images, Images::Fetched { images, .. } if !images.is_empty())
            && matches!(&m.body, Body::Read { doc: Some(d), .. } if d.laid.is_some())
    })
}

#[tokio::test]
async fn images_wait_for_a_gesture_and_always_needs_a_proven_sender() {
    let mut s = scene(true).await;
    let newsletter = s.mail("inbox-06-lettre.eml");
    s.open("inbox-06-lettre.eml").await;
    let remote = mail_of(&s.w.window, newsletter).unwrap().remote;
    assert!(remote >= 5, "the newsletter's remote images: {remote}");
    assert!(s.web.asked().is_empty(), "nothing fetched before a gesture");
    assert!(s.w.shows(&words::images_blocked(FR, remote as u64)));
    let always = words::show_always(FR, "lettre@batiment-numerique.example");
    assert!(s.w.shows(&always), "DMARC passes: \"toujours\" offered");

    // "Afficher pour ce mail": fetched by the worker, drawn with them.
    s.w.click(words::SHOW_ONCE.get(FR));
    s.w.until("the newsletter's images fetched and drawn", |w| {
        laid_with_images(w, newsletter)
    })
    .await;
    assert!(
        s.web
            .asked()
            .iter()
            .all(|u| u.starts_with("https://img.batiment-numerique.example/"))
    );
    assert!(s.w.shows(words::IMAGES_SHOWN_ONCE.get(FR)));

    // The phishing mail, and one whose DMARC fails: blocked, no
    // "toujours", nothing fetched.
    let asked = s.web.asked().len();
    for (file, from) in [
        ("inbox-02-colibri.eml", "suivi@colibri-notif.example"),
        ("inbox-21-rivage.eml", "contact@atelier-rivage.example"),
    ] {
        s.open(file).await;
        let message = s.mail(file);
        let remote = mail_of(&s.w.window, message).unwrap().remote;
        assert!(remote > 0, "{file}");
        assert!(
            s.w.shows(&words::images_blocked(FR, remote as u64)),
            "{file}"
        );
        assert!(!s.w.shows(&words::show_always(FR, from)), "{file}");
    }
    assert_eq!(s.web.asked().len(), asked);

    // A proven sender, always: the background process adds it to the
    // account's list, and its images come.
    let ondine = s.mail("inbox-22-ondine.eml");
    s.open("inbox-22-ondine.eml").await;
    assert!(s.web.asked().len() == asked);
    s.w.click(&words::show_always(FR, "info@news.banque-ondine.example"));
    s.w.until("the bank's images allowed for its sender", |w| {
        laid_with_images(w, ondine)
    })
    .await;
    let recorder = s.recorder.as_ref().unwrap();
    assert!(matches!(
        recorder.requests("allow_images").as_slice(),
        [Request::Settings(SettingsRequest::AllowImages { message, on: true, .. })] if *message == ondine
    ));
    assert!(s.w.shows(&words::images_shown_for(
        FR,
        "info@news.banque-ondine.example"
    )));
    drop(s.bench);
}

#[tokio::test]
async fn an_answer_that_is_not_an_image_is_said_not_left_grey() {
    // Every address answers a page, as a host refusing a client does.
    let web = FakeWeb::new(|_| Some(b"<html><body>Forbidden</body></html>".to_vec()));
    let mut s = scene_with(false, web, None).await;
    let newsletter = s.mail("inbox-06-lettre.eml");
    s.open("inbox-06-lettre.eml").await;
    s.w.click(words::SHOW_ONCE.get(FR));
    s.w.until("the answers fetched, none drawn, all counted", |w| {
        mail_of(w, newsletter).is_some_and(|m| {
            matches!(&m.images, Images::Fetched { images, failed, .. } if images.is_empty() && *failed > 0)
                && matches!(&m.body, Body::Read { doc: Some(d), .. } if d.laid.is_some())
        })
    })
    .await;
    let asked = s.web.asked();
    let mut distinct = asked.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(asked.len(), distinct.len(), "each address once: {asked:?}");
    let failed = match &mail_of(&s.w.window, newsletter).unwrap().images {
        Images::Fetched { failed, .. } => *failed,
        other => panic!("{other:?}"),
    };
    assert_eq!(failed, asked.len());
    assert!(s.w.shows(&words::images_failed(FR, failed as u64)));
    drop(s.bench);
}

#[tokio::test]
async fn a_deceptive_link_asks_first_and_one_check_is_a_line() {
    let mut s = scene(false).await;
    s.open("inbox-22-ondine.eml").await;
    let deceptive = words::deceptive(
        FR,
        words::Deceptive {
            text: "banque-ondine.example",
            target: "ondine-releves.example",
        },
    );
    assert!(s.w.shows(&deceptive), "one check: a line");
    assert!(!s.w.shows(words::CHECKED_HERE.get(FR)), "no box");

    // Tab to the first link, the deceptive one: Enter asks first.
    s.w.update(Message::Reader(Msg::Key(Key::Next)));
    s.w.update(Message::List(list::Message::Key(list::Key::Open)));
    s.w.until("the deceptive link's sheet", |w| {
        w.reader().sheet().is_some()
    })
    .await;
    assert!(s.w.shows(words::LINK_TITLE.get(FR)));
    assert_eq!(noted(&s.started), "");
    s.w.click(words::DO_NOT_OPEN.get(FR));
    s.w.until("the sheet closed", |w| w.reader().sheet().is_none())
        .await;
    assert_eq!(noted(&s.started), "", "nothing opened");

    // The next link is plain: to the browser (the portal's, else this).
    s.w.update(Message::Reader(Msg::Key(Key::Next)));
    s.w.update(Message::List(list::Message::Key(list::Key::Open)));
    let started = s.started.clone();
    s.w.until("the plain link in the browser", move |_| {
        !noted(&started).is_empty()
    })
    .await;
    assert_eq!(
        noted(&s.started),
        "browser https://news.banque-ondine.example/aide\n"
    );

    // The deceptive one, opened anyway.
    s.w.update(Message::Reader(Msg::Key(Key::Previous)));
    s.w.update(Message::List(list::Message::Key(list::Key::Open)));
    s.w.until("the sheet again", |w| w.reader().sheet().is_some())
        .await;
    s.w.click(words::OPEN_ANYWAY.get(FR));
    let started = s.started.clone();
    s.w.until("the deceptive link opened anyway", move |_| {
        noted(&started).lines().count() == 2
    })
    .await;
    assert_eq!(
        noted(&s.started).lines().nth(1),
        Some("browser https://suivi.ondine-releves.example/r?c=8812")
    );

    // Authentication failing alone: a line, no box, no chip.
    s.open("inbox-21-rivage.eml").await;
    let auth = words::auth_gmail(FR, "SPF, DKIM et DMARC");
    assert!(s.w.shows(&auth), "one check: a line");
    assert!(!s.w.shows(words::CHECKED_HERE.get(FR)));
    // Both: the box, and the row's chip.
    s.open("inbox-02-colibri.eml").await;
    assert!(s.w.shows(words::CHECKED_HERE.get(FR)), "both: the box");
    let rows = |file: &str| {
        let message = s.mail(file);
        let store = s.store();
        async move {
            let conversation = store
                .read(move |r| r.briefs(&[message], &Audience::User).unwrap())
                .await
                .unwrap()[0]
                .conversation;
            store
                .read(move |r| r.rows(&[(conversation, message)], None).unwrap())
                .await
                .unwrap()[0]
                .suspect
        }
    };
    assert!(rows("inbox-02-colibri.eml").await, "both: the chip");
    assert!(!rows("inbox-21-rivage.eml").await);
    assert!(!rows("inbox-22-ondine.eml").await);
    assert!(s.w.shows(owl_words::list::SUSPECT.get(FR)));
}

#[tokio::test]
async fn a_program_is_only_saved_and_a_save_never_overwrites() {
    let mut s = scene(false).await;
    let dumas = s.mail("inbox-23-dumas.eml");
    s.open("inbox-23-dumas.eml").await;
    let Body::Read { content, .. } = s.body(dumas) else {
        panic!("Claire's mail is read");
    };
    let programs: Vec<bool> = content.kinds.iter().map(|k| k.program).collect();
    assert_eq!(programs, [false, false, true, true]);
    assert_eq!(content.kinds[2].badge, "EXE");
    for name in [
        "planning-lot-2.pdf",
        "accueil.png",
        "facture.pdf.exe",
        "deployer.sh",
    ] {
        assert!(s.w.shows(name), "{name}'s card");
    }

    // A program and a script do not open.
    s.w.update(Message::Reader(Msg::OpenAttachment(dumas, 2)));
    s.w.update(Message::Reader(Msg::OpenAttachment(dumas, 3)));
    // The PDF opens from a private copy.
    s.w.update(Message::Reader(Msg::OpenAttachment(dumas, 0)));
    let started = s.started.clone();
    s.w.until("the PDF handed to its application", move |_| {
        !noted(&started).is_empty()
    })
    .await;
    let opened = noted(&s.started);
    let lines: Vec<&str> = opened.lines().collect();
    let [line] = lines.as_slice() else {
        panic!("only the PDF opened: {opened}");
    };
    let copy = std::path::PathBuf::from(line.strip_prefix("opener ").unwrap());
    let open_dir = s.bench.paths.runtime_dir().join("open");
    assert!(copy.starts_with(&open_dir), "{}", copy.display());
    assert!(std::fs::read(&copy).unwrap().starts_with(b"%PDF-"));
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&open_dir).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);

    // Saved where a file of that name is: beside it, never over it.
    let downloads = s.bench.sandbox.home().join("Téléchargements");
    let there = downloads.join("planning-lot-2.pdf");
    std::fs::write(&there, b"mine").unwrap();
    s.w.update(Message::Reader(Msg::SaveAttachment(dumas, 0)));
    s.w.until("the PDF saved", move |w| {
        mail_of(w, dumas).is_some_and(|m| m.notice.is_some())
    })
    .await;
    assert_eq!(std::fs::read(&there).unwrap(), b"mine");
    let beside = downloads.join("planning-lot-2 (2).pdf");
    assert!(std::fs::read(&beside).unwrap().starts_with(b"%PDF-"));
    assert!(s.w.shows(&words::saved(
        FR,
        "~/Téléchargements/planning-lot-2 (2).pdf"
    )));

    // The program is saved, and only saved.
    s.w.update(Message::Reader(Msg::SaveAttachment(dumas, 2)));
    let saved = downloads.join("facture.pdf.exe");
    s.w.until("the program saved", move |_| saved.is_file())
        .await;
    assert_eq!(noted(&s.started).lines().count(), 1);
}

/// The width `message`'s body is laid out at, once laid out, and the
/// page's own.
fn laid_widths(w: &owl_window::Window, message: LocalId) -> Option<(f32, f32)> {
    match &mail_of(w, message)?.body {
        Body::Read { doc: Some(doc), .. } => Some((doc.width, doc.laid.as_ref()?.width)),
        _ => None,
    }
}

/// #173, section 6.4.1: in panes of 600, 720, 932 and 1,400 px, the
/// column is the pane's width up to 1100 px, the body 508, 628, 840 and
/// 840 px wide as iced lays it out, a designed mail's page up to 800 in
/// it, plain mail at text's measure (840), the reader's fallback text too.
#[tokio::test]
async fn the_column_follows_the_pane_up_to_1100_px() {
    use iced::Size;
    use owl_window::reader::PageEvent;

    let mut s = scene(false).await;
    let newsletter = s.mail("inbox-06-lettre.eml");
    let lenoir = s.mail("inbox-01-lenoir.eml");
    let aside = owl_window::sidebar::WIDTH + owl_window::list::WIDTH + owl_window::list::LINE;
    for (pane, body) in [
        (600.0, 508.0),
        (720.0, 628.0),
        (932.0, 840.0),
        (1400.0, 840.0),
    ] {
        let size = (pane + aside, 900.0);
        s.w.size = size;
        s.w.update(Message::Resized(Size::new(size.0, size.1)));
        s.open("inbox-01-lenoir.eml").await;
        s.w.until("plain mail laid out at the pane's", move |w| {
            laid_widths(w, lenoir).is_some_and(|(at, _)| at == body)
        })
        .await;
        // Plain mail keeps text's measure.
        let (_, page) = laid_widths(&s.w.window, lenoir).unwrap();
        assert_eq!(page, body.min(MEASURE), "pane {pane}");

        s.open("inbox-06-lettre.eml").await;
        s.w.until("the newsletter laid out at the pane's", move |w| {
            laid_widths(w, newsletter).is_some_and(|(at, _)| at == body)
        })
        .await;
        assert_eq!(
            laid_widths(&s.w.window, newsletter),
            Some((body, body.min(800.0))),
            "pane {pane}"
        );
        // As iced lays the window out: the column, and the body's page
        // as wide as the reader was asked (else it asks again).
        let mut ui = crate::common::simulator(&s.w.window, size);
        let column = ui.find(reader::column_id()).unwrap().bounds();
        assert_eq!(column.width, pane.min(1100.0), "pane {pane}");
        ui.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        ))]);
        let widths: Vec<f32> = ui
            .into_messages()
            .filter_map(|m| match m {
                Message::Reader(Msg::Page(_, PageEvent::Width(width))) => Some(width),
                _ => None,
            })
            .collect();
        assert!(widths.is_empty(), "pane {pane}: {widths:?}");
    }

    // The fallback text, when the reader is down: text's measure too.
    let pid = s.w.window.reader().pid().unwrap();
    // The reader the window started, by its PID.
    kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::KILL).unwrap();
    s.w.until("the plain alternative shown", move |w| {
        mail_of(w, newsletter).is_some_and(|m| matches!(m.body, Body::Read { fallback: true, .. }))
    })
    .await;
    let raw = std::fs::read(
        owl_bench::fixture("world")
            .join("travail")
            .join("inbox-06-lettre.eml"),
    )
    .unwrap();
    let plain = owl_mime::display(&raw).unwrap().text.unwrap();
    let mut ui = crate::common::simulator(&s.w.window, s.w.size);
    let text = ui.find(plain.trim()).unwrap().bounds();
    assert_eq!(text.width, MEASURE);
}

/// Text's measure, plain mail's page at most.
const MEASURE: f32 = owl_reader::protocol::MEASURE as f32;

#[tokio::test]
async fn a_killed_reader_shows_the_plain_alternative() {
    let mut s = scene(false).await;
    let newsletter = s.mail("inbox-06-lettre.eml");
    s.open("inbox-06-lettre.eml").await;
    let pid = s.w.window.reader().pid().unwrap();
    // The reader the window started, by its PID.
    kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::KILL).unwrap();
    s.w.until("the plain alternative shown", move |w| {
        mail_of(w, newsletter).is_some_and(|m| matches!(m.body, Body::Read { fallback: true, .. }))
    })
    .await;
    let raw = std::fs::read(
        owl_bench::fixture("world")
            .join("travail")
            .join("inbox-06-lettre.eml"),
    )
    .unwrap();
    let plain = owl_mime::display(&raw).unwrap().text.unwrap();
    assert!(s.w.shows(plain.trim()));

    // Another reader came: the next mail is drawn.
    s.w.until("another reader", move |w| {
        w.reader().pid().is_some_and(|p| p != pid)
    })
    .await;
    // The one killed was waited for: no zombie of it (#232).
    assert!(
        owl_bench::reaped(pid).await,
        "the killed reader stays a zombie"
    );
    s.open("inbox-21-rivage.eml").await;
    let rivage = s.mail("inbox-21-rivage.eml");
    assert!(matches!(
        s.body(rivage),
        Body::Read {
            doc: Some(_),
            fallback: false,
            ..
        }
    ));
}

/// Gmail's spam is copied by its headers only: "Le copier maintenant"
/// asks `fetch_now`, and the `changed` that follows draws it whole.
#[tokio::test]
async fn a_header_only_message_is_copied_now_and_drawn_whole() {
    use owl_bench::{FakeGoa, Gmail, GoaAccount, Locale, Proxy};
    const GOA: &str = "account_1763000000_0";
    const ADDRESS: &str = "_ada.lovelace@gmail.com";

    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    dovecot.seed_fixture("Junk", "three");
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA, ADDRESS)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let _daemon = bench.start_daemon_on(&bus, &proxy).await;
    // The account added as the sheets would, its copy started.
    let link = owl_link::Client::connect(&bench.paths.socket(), Hello::new(Speaker::Window))
        .await
        .unwrap();
    let tried: owl_link::TrySignInAnswer = link
        .typed(Request::Account(AccountRequest::TrySignIn {
            address: ADDRESS.to_owned(),
            sign_in: owl_config::SignInMethod::Goa,
            goa_account: Some(GOA.to_owned()),
            server: None,
            app_password: None,
            smtp: None,
            smtp_tls: None,
            user: None,
        }))
        .await
        .unwrap();
    let _: owl_link::AddAccountAnswer = link
        .typed(Request::Account(AccountRequest::AddAccount(
            AddAccount::Attempt {
                attempt: tried.attempt,
                name: "Travail".to_owned(),
                colour: None,
                presence: owl_config::Presence::Notify,
            },
        )))
        .await
        .unwrap();
    let _: owl_link::StartCopyAnswer = link
        .typed(Request::Account(AccountRequest::StartCopy {
            account: id("travail"),
        }))
        .await
        .unwrap();
    let recorder = Recorder::start(
        bench.sandbox.root().join("recorder.sock"),
        bench.paths.socket(),
    );
    let (desktop, _started, _web) = reader_desktop(&bench);
    let boot = world_boot(&bench, "travail", FR, desktop);
    let mut w = Driven::boot(&bench, Some(recorder.socket()), boot);
    w.until("the copy done, a reader", |w| {
        w.state(&id("travail"))
            .is_some_and(|s| s.state == SyncState::UpToDate)
            && w.store(&id("travail")).is_some()
            && w.reader().pid().is_some()
    })
    .await;

    // A spam's header: shown in the reader as it is.
    let store = w.window.store(&id("travail")).cloned().unwrap();
    let junk = store
        .read(|r| {
            (1..=20)
                .map(LocalId)
                .find(|id| matches!(r.read_raw(*id), Err(owl_store::ReadError::HeadersOnly(_))))
        })
        .await
        .unwrap()
        .expect("a spam by its header");
    let conversation = store
        .read(move |r| r.briefs(&[junk], &Audience::User).unwrap())
        .await
        .unwrap()[0]
        .conversation;
    w.update(Message::Reader(Msg::Show {
        account: id("travail"),
        store: store.clone(),
        opened: Opened {
            conversation,
            message: junk,
            named: false,
        },
    }));
    w.until("the header only", move |w| {
        mail_of(w, junk).is_some_and(|m| matches!(m.body, Body::HeadersOnly))
    })
    .await;
    assert!(w.shows(words::HEADERS_ONLY.get(FR)));

    w.click(words::FETCH_NOW.get(FR));
    w.until("copied whole, drawn whole", move |w| {
        mail_of(w, junk).is_some_and(|m| settled(&m.body) && matches!(m.body, Body::Read { .. }))
    })
    .await;
    assert!(matches!(
        recorder.requests("fetch_now").as_slice(),
        [Request::Account(AccountRequest::FetchNow { message, .. })] if *message == junk
    ));
    assert!(!w.shows(words::HEADERS_ONLY.get(FR)));
}

/// S40: a suspect mail offers no reply at its foot; a plain one does.
#[tokio::test]
async fn a_suspect_mail_has_no_reply_at_its_foot() {
    let mut s = scene(true).await;
    s.open("inbox-22-ondine.eml").await;
    assert!(s.w.shows("Transférer"), "a plain mail: the foot");
    s.open("inbox-02-colibri.eml").await;
    assert!(!s.w.shows("Transférer"), "a suspect mail: no foot");
}

/// The window's view kept from one update to the next, as the window
/// keeps its widgets: a scroll stays where it was left.
struct Held {
    cache: Option<iced_runtime::user_interface::Cache>,
    renderer: iced::Renderer,
}

/// Where the page is: its offset, a mail's top in its content, the
/// offset's furthest, and the pane.
#[derive(Debug, Clone, Copy)]
struct Where {
    offset: f32,
    top: f32,
    most: f32,
    pane: iced::Rectangle,
}

impl Where {
    /// The mail is where the page opens on it: at the pane's top, or as
    /// far as the page goes.
    fn on_it(&self) -> bool {
        let want = (self.top - reader::anchor::ABOVE).max(0.0).min(self.most);
        (self.offset - want).abs() < 0.5
    }
}

/// Looks for the scrollable and a mail's box.
struct Placed {
    mail: iced::widget::Id,
    pane: Option<(iced::Rectangle, iced::Rectangle, iced::Vector)>,
    top: Option<f32>,
}

impl iced::advanced::widget::Operation for Placed {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&self.mail) {
            self.top = Some(bounds.y);
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::widget::Id>,
        bounds: iced::Rectangle,
        content_bounds: iced::Rectangle,
        translation: iced::Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if self.pane.is_none() && id == Some(&reader::scrollable_id()) {
            self.pane = Some((bounds, content_bounds, translation));
        }
    }
}

type Ui<'a> = iced_runtime::UserInterface<'a, Message, iced::Theme, iced::Renderer>;

impl Held {
    fn new(w: &owl_window::Window) -> Held {
        // The fonts, loaded by a simulator.
        drop(crate::common::simulator(w, (1280.0, 800.0)));
        let backend = std::env::var("ICED_TEST_BACKEND").ok();
        let renderer = iced::futures::executor::block_on(
            <iced::Renderer as iced::advanced::renderer::Headless>::new(
                owl_window::fonts::MANROPE,
                iced::Pixels(14.0),
                backend.as_deref(),
            ),
        )
        .expect("a headless renderer");
        Held {
            cache: None,
            renderer,
        }
    }

    /// `w`'s view laid out again over what was kept, and `act` on it.
    fn with<T>(
        &mut self,
        w: &owl_window::Window,
        act: impl FnOnce(&mut Ui<'_>, &mut iced::Renderer) -> T,
    ) -> T {
        let mut ui = Ui::build(
            w.view(),
            iced::Size::new(1280.0, 800.0),
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let out = act(&mut ui, &mut self.renderer);
        self.cache = Some(ui.into_cache());
        out
    }

    /// Where the page is, `mail`'s top measured.
    fn placed(&mut self, w: &owl_window::Window, mail: LocalId) -> Where {
        self.with(w, |ui, renderer| {
            let mut placed = Placed {
                mail: reader::anchor::mail_id(mail),
                pane: None,
                top: None,
            };
            ui.operate(renderer, &mut placed);
            let (pane, content, offset) = placed.pane.expect("the conversation's scrollable");
            Where {
                offset: offset.y,
                top: placed.top.expect("the mail in the page") - content.y,
                most: (content.height - pane.height).max(0.0),
                pane,
            }
        })
    }

    /// The wheel turned over the page: what the window is told.
    fn wheel(&mut self, w: &owl_window::Window, at: iced::Point, by: f32) -> Vec<Message> {
        self.with(w, |ui, renderer| {
            let mut messages = Vec::new();
            let _ = ui.update(
                &[iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
                    delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -by },
                })],
                iced::mouse::Cursor::Available(at),
                renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            messages
        })
    }
}

/// Every open mail of the conversation shown read and laid out, `n` of
/// them.
pub fn all_laid(w: &owl_window::Window, n: usize) -> bool {
    w.reader().shown().is_some_and(|s| {
        s.mails.len() == n && s.mails.iter().filter(|m| m.open).all(|m| settled(&m.body))
    })
}

/// The open mails, by file name, of those `names` gives.
fn open_ones<'n>(s: &Scene, names: &[&'n str]) -> Vec<&'n str> {
    names
        .iter()
        .copied()
        .filter(|name| mail_of(&s.w.window, s.mail(name)).is_some_and(|m| m.open))
        .collect()
}

const LONG: [&str; 9] = [
    "archive-01-martin.eml",
    "archive-02-lenoir.eml",
    "archive-03-martin.eml",
    "archive-04-lenoir.eml",
    "archive-05-martin.eml",
    "archive-06-lenoir.eml",
    "inbox-07-lenoir.eml",
    "inbox-08-lenoir.eml",
    "sent-09-martin.eml",
];

/// S47 (smoothness.md, section 5): nine mails, two unread; the read ones
/// above folded and the page opened on the oldest unread, the
/// third-from-last, its top at the pane's top in the first layout.
#[tokio::test]
async fn a_long_conversation_opens_on_its_oldest_unread() {
    let mut s = scene_long().await;
    s.open("inbox-07-lenoir.eml").await;
    s.w.until("its open mails laid out", |w| all_laid(w, 9))
        .await;
    let unread = s.mail("inbox-07-lenoir.eml");
    assert_eq!(s.w.window.reader().shown().unwrap().to_read, Some(unread));
    assert_eq!(
        open_ones(&s, &LONG),
        [
            "inbox-07-lenoir.eml",
            "inbox-08-lenoir.eml",
            "sent-09-martin.eml"
        ]
    );
    let at = Held::new(&s.w.window).placed(&s.w.window, unread);
    assert!(
        at.top > at.pane.height / 2.0,
        "folded mails above it: {at:?}"
    );
    assert!(
        at.top - reader::anchor::ABOVE <= at.most,
        "reached whole: {at:?}"
    );
    assert!(at.on_it(), "{at:?}");
}

/// From a notification, on the mail it told of, though an older one is
/// unread; all read, on the last.
#[tokio::test]
async fn a_notification_s_mail_or_the_last_when_all_are_read() {
    let mut s = scene_long().await;
    let told = s.mail("inbox-08-lenoir.eml");
    let conversation = s.conversation(told).await;
    s.w.update(Message::Link(owl_window::link::LinkEvent::Event(Box::new(
        owl_link::Event::Show {
            account: Some(id("travail")),
            conversation: Some(conversation),
            message: Some(told),
            activation_token: None,
            sheet: None,
            place: None,
            outbox: None,
            mailto: None,
        },
    ))));
    s.w.until("the conversation laid out", |w| all_laid(w, 9))
        .await;
    assert_eq!(s.w.window.reader().shown().unwrap().to_read, Some(told));
    assert_eq!(
        open_ones(&s, &LONG),
        [
            "inbox-07-lenoir.eml",
            "inbox-08-lenoir.eml",
            "sent-09-martin.eml"
        ],
        "the unread one above stays open"
    );
    let at = Held::new(&s.w.window).placed(&s.w.window, told);
    assert!(at.on_it(), "{at:?}");

    // Lenoir's quote: all of it read.
    let quote = s.conversation(s.mail("inbox-02-lenoir.eml")).await;
    s.w.update(Message::List(list::Message::Press(Spot::Conversation(
        quote,
    ))));
    s.w.until("the quote laid out", move |w| {
        w.reader().shown().is_some_and(|s| {
            s.conversation == quote
                && s.read.is_some()
                && s.mails.iter().filter(|m| m.open).all(|m| settled(&m.body))
        })
    })
    .await;
    let n = s.w.window.reader().shown().unwrap().mails.len();
    let shown = s.w.window.reader().shown().unwrap();
    let last = shown.mails.last().unwrap().read.id;
    assert!(n > 1, "a conversation of {n}");
    assert_eq!(shown.to_read, Some(last));
    let at = Held::new(&s.w.window).placed(&s.w.window, last);
    assert!(at.on_it(), "{at:?}");
}

/// Once he scrolled, a reply that comes is added below and the page stays
/// where he left it.
#[tokio::test]
async fn a_reply_after_a_scroll_leaves_the_page_where_it_was() {
    let mut s = scene_long().await;
    s.open("inbox-07-lenoir.eml").await;
    s.w.until("its open mails laid out", |w| all_laid(w, 9))
        .await;
    let unread = s.mail("inbox-07-lenoir.eml");
    let mut held = Held::new(&s.w.window);
    let opened = held.placed(&s.w.window, unread);
    assert!(opened.on_it(), "{opened:?}");

    for message in held.wheel(&s.w.window, opened.pane.center(), 150.0) {
        s.w.update(message);
    }
    assert!(
        !s.w.window.reader().shown().unwrap().opening,
        "the page is his"
    );
    let scrolled = held.placed(&s.w.window, unread);
    assert!(
        (scrolled.offset - opened.offset).abs() > 1.0,
        "the wheel moved it: {opened:?} {scrolled:?}"
    );

    // Gérard's reply, copied in.
    let reply = "From: Gérard Lenoir <gerard.lenoir@verrieres-lenoir.example>\r\n\
To: Alex Martin <alex.martin@ondine.example>\r\n\
Subject: Re: Reprise du portail client\r\n\
Date: Fri, 04 Dec 2026 09:30:00 +0100\r\n\
Message-ID: <long-10@verrieres-lenoir.example>\r\n\
In-Reply-To: <long-9@ondine.example>\r\n\
References: <long-1@ondine.example> <long-9@ondine.example>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
Content-Transfer-Encoding: 8bit\r\n\
\r\n\
Merci Alex, j'attends votre retour.\r\n\
\r\n\
Gérard\r\n";
    {
        let mut store = s.bench.writer("travail");
        crate::common::put_mail(
            &mut store,
            TRAVAIL,
            reply.as_bytes(),
            3100,
            "inbox-10-lenoir.eml",
        );
        owl_sync::threads::thread_new(&mut store).unwrap();
    }
    s.w.update(Message::Link(owl_window::link::LinkEvent::Event(Box::new(
        owl_link::Event::Changed {
            account: id("travail"),
            seq: 1_000,
            kinds: owl_link::Kinds::all(),
        },
    ))));
    s.w.until("the reply laid out", |w| all_laid(w, 10)).await;
    let after = held.placed(&s.w.window, unread);
    assert!(
        (after.offset - scrolled.offset).abs() < 0.5 && (after.top - scrolled.top).abs() < 0.5,
        "{scrolled:?} {after:?}"
    );
}

/// Mail `message`'s laid-out page: its number and layout.
fn laid_of(w: &owl_window::Window, message: LocalId) -> Option<(u64, owl_reader::LaidOut)> {
    match &mail_of(w, message)?.body {
        Body::Read { doc: Some(doc), .. } => Some((doc.id, (**doc.laid.as_ref()?).clone())),
        _ => None,
    }
}

/// The history line's name and expanded state, in the reader's subtree.
fn fold_said(laid: &owl_reader::LaidOut) -> Option<(String, Option<bool>)> {
    laid.tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .find(|n| n.role() == accesskit::Role::Button)
        .map(|n| (n.label().unwrap_or_default().to_owned(), n.is_expanded()))
}

#[tokio::test]
async fn a_reply_s_quoted_history_folds_to_one_line() {
    let mut s = scene_quotes().await;
    s.open("inbox-quote-01-gmail.eml").await;
    let message = s.mail("inbox-quote-01-gmail.eml");
    let folded = move |open: bool| {
        move |w: &owl_window::Window| {
            laid_of(w, message).is_some_and(|(_, l)| l.fold.is_some_and(|f| f.open == open))
        }
    };
    // Folded by default, named and stated for a screen reader.
    s.w.until("the history folded", folded(false)).await;
    let (doc, laid) = laid_of(&s.w.window, message).unwrap();
    assert_eq!(
        fold_said(&laid),
        Some(("Historique, 3 messages".to_owned(), Some(false)))
    );

    // A press on the line unfolds it.
    press_line(&mut s, doc, laid.fold.unwrap().rect).await;
    s.w.until("the history unfolded", folded(true)).await;
    let (_, laid) = laid_of(&s.w.window, message).unwrap();
    assert_eq!(
        fold_said(&laid),
        Some(("Historique, 3 messages".to_owned(), Some(true)))
    );
    assert!(seen(&laid).contains("Comme convenu"));

    // Tab to the line, Enter: folded again, and the line keeps the keys.
    for _ in 0..laid.fold.unwrap().after + 1 {
        s.w.update(Message::Reader(Msg::Key(Key::Next)));
    }
    s.w.update(Message::List(list::Message::Key(list::Key::Open)));
    s.w.until("the history folded again", folded(false)).await;
    s.w.until("the line focused again", |w| w.reader().link_focused())
        .await;
    let (_, laid) = laid_of(&s.w.window, message).unwrap();
    assert!(!seen(&laid).contains("Comme convenu"));
}

/// Whether mail `message` is laid out with its history `open`.
pub fn history_is(w: &owl_window::Window, message: LocalId, open: bool) -> bool {
    laid_of(w, message).is_some_and(|(_, l)| l.fold.is_some_and(|f| f.open == open))
}

/// A search whose words are only in a reply's quoted history: the hit
/// opens with its history unfolded; folded again, it stays folded
/// (section 6.3).
#[tokio::test]
async fn a_search_hit_inside_the_history_unfolds_it() {
    let mut s = scene_quotes().await;
    let message = s.mail("inbox-quote-01-gmail.eml");
    let conversation = s.conversation(message).await;
    s.w.update(Message::Search(search::Msg::Input(
        "convenu forfait".to_owned(),
    )));
    s.w.update(Message::Search(search::Msg::Run));
    s.w.until("the reply found", move |w| {
        w.search()
            .shown()
            .is_some_and(|s| s.done() && s.hits().iter().any(|h| h.conversation == conversation))
    })
    .await;
    let hit = s.w.window.search().shown().unwrap().hits()[0];
    assert_eq!(hit.conversation, conversation);
    s.w.update(Message::Search(search::Msg::Press(hit.id())));
    s.w.until("the hit's history unfolded", move |w| {
        history_is(w, message, true) && mail_of(w, message).is_some_and(|m| m.history_open)
    })
    .await;
    let (doc, laid) = laid_of(&s.w.window, message).unwrap();
    assert!(seen(&laid).contains("Comme convenu"));

    // Folded by a press: the search's words no longer unfold it.
    press_line(&mut s, doc, laid.fold.unwrap().rect).await;
    s.w.until("the history folded again", move |w| {
        history_is(w, message, false)
    })
    .await;
    assert!(!mail_of(&s.w.window, message).unwrap().history_open);
}

/// A reply's own image shown once allowed; its history's only when the
/// history unfolds (section 6.3: fewer requests).
#[tokio::test]
async fn a_folded_history_s_images_are_fetched_once_it_unfolds() {
    let mut s = scene_quotes().await;
    let message = s.mail("inbox-quote-08-images.eml");
    s.open("inbox-quote-08-images.eml").await;
    s.w.click(words::SHOW_ONCE.get(FR));
    s.w.until("its own image drawn", move |w| {
        laid_with_images(w, message) && history_is(w, message, false)
    })
    .await;
    assert_eq!(s.web.asked(), ["https://plans.example.com/etage.png"]);

    let (doc, laid) = laid_of(&s.w.window, message).unwrap();
    press_line(&mut s, doc, laid.fold.unwrap().rect).await;
    s.w.until("the history's image fetched and drawn", move |w| {
        let both = mail_of(w, message).is_some_and(
            |m| matches!(&m.images, Images::Fetched { images, failed: 0, .. } if images.len() == 2),
        );
        both && laid_of(w, message)
            .is_some_and(|(_, l)| l.fold.is_some_and(|f| f.open) && l.remote.is_empty())
    })
    .await;
    let mut asked = s.web.asked();
    asked.sort();
    assert_eq!(
        asked,
        [
            "https://photos.example.com/chantier.png",
            "https://plans.example.com/etage.png"
        ]
    );
}

/// The pointer pressed on mail `doc`'s history line, at `line`.
async fn press_line(s: &mut Scene, doc: u64, line: owl_reader::Rect) {
    let (x, y) = (line.x + line.w / 2.0, line.y + line.h / 2.0);
    let pointer = |kind| Message::Reader(Msg::Page(doc, PageEvent::Pointer { x, y, kind }));
    s.w.update(pointer(PointerKind::Move));
    s.w.until("the line under the pointer", move |w| {
        w.reader().hovered().is_some_and(|(d, _)| d == doc)
    })
    .await;
    s.w.update(pointer(PointerKind::Down {
        clicks: 1,
        extend: false,
    }));
    s.w.update(pointer(PointerKind::Up));
}

/// The text a person sees, from the reader's subtree.
fn seen(laid: &owl_reader::LaidOut) -> String {
    laid.tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == accesskit::Role::TextRun)
        .filter_map(|(_, n)| n.value())
        .collect::<Vec<_>>()
        .join(" ")
}
