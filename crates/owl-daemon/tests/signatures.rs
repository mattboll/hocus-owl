//! An address's signature with an image or HTML through the link
//! (richer-writing.md section 2; #102): the window's requests alone.
//! "Reprendre ta signature de Gmail" finds the newest block Gmail wrote in
//! the copy's Sent, then an older one; the HTML and an image given in
//! 512 KiB pieces; "Image…"'s file named by its path; back to text; the
//! command line and an agent refused each. Then section 2.8's bench: a
//! signature with a logo and a link, sent to the bench's SMTP and opened
//! in our reader, shows the logo from the mail's own part and asks for
//! nothing; its plain part says it in words.

use std::time::{Duration, Instant};

use accesskit::Role;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use owl_bench::{FakeGoa, Gmail, GoaAccount, Locale, Proxy, Smtp, SmtpSetup};
use owl_link::{
    CallError, Client, DraftFieldsLine, Person, Problem, Request, SettingsRequest,
    SignatureImageFrom, SignatureImageLine,
};
use owl_reader::{Body, ErrorCode, Event, Isolation, Load, Reader, Theme, Tile};
use owl_types::{DraftId, DraftMode, Origin, OutboxState};

use crate::common::{Bench, id};
use crate::drafts::{BOB, GOA_ID, IDENTITY, copied};

const ADDRESS: &str = "_adalovelace@gmail.com";
const PATIENCE: Duration = Duration::from_secs(90);
/// The logo's colour, kept as is in the light theme.
const PLUM: [u8; 3] = [142, 36, 98];
/// "Image…"'s placeholder source, as the window names it.
const PICKED: &str = "cid:image1@hocus-owl";

/// A PNG of `w`×`h`, every pixel `rgb`.
fn logo(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let pixels: Vec<u8> = (0..w * h).flat_map(|_| rgb).collect();
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    out
}

/// A mail Gmail's page sent from the address: `block` its HTML, `logo` a
/// `cid:logo1` part beside it.
fn sent_by_gmail(id: &str, date: &str, block: &str, logo: Option<&[u8]>) -> Vec<u8> {
    let mut out = format!(
        "From: Ada Lovelace <{ADDRESS}>\r\nTo: =?UTF-8?Q?G=C3=A9rard_Lenoir?= <gerard@client.example>\r\n\
         Subject: Devis\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/related; boundary=\"b\"\r\n\r\n\
         --b\r\nContent-Type: text/html; charset=UTF-8\r\n\r\n<div>Voici le devis.</div>{block}\r\n"
    );
    if let Some(logo) = logo {
        out.push_str(&format!(
            "--b\r\nContent-Type: image/png\r\nContent-ID: <logo1>\r\n\
             Content-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            STANDARD.encode(logo)
        ));
    }
    out.push_str("--b--\r\n");
    out.into_bytes()
}

async fn refused(client: &Client, request: Request) -> Problem {
    match client.call(request).await {
        Err(CallError::Answer(problem)) => problem,
        other => panic!("not refused: {other:?}"),
    }
}

/// The Gmail account copied through the proxy's layer, `$seed` written
/// into Dovecot first; its sends to the bench's SMTP, which files them in
/// Sent. A macro: the servers borrow the bench.
macro_rules! world {
    ($bench:ident, $daemon:ident, $smtp:ident, |$dovecot:ident| $seed:block) => {
        let $bench = Bench::new();
        let bus = $bench.sandbox.bus();
        let $dovecot = $bench.sandbox.gmail_dovecot();
        $dovecot.seed_fixture("INBOX", "three");
        $seed
        let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
        let proxy = Proxy::gmail(
            $dovecot.addr(),
            Gmail::new(Locale::French).tokens(goa.tokens()),
        );
        let $smtp = Smtp::gmail(
            SmtpSetup {
                tokens: goa.tokens().clone(),
                ..SmtpSetup::default()
            },
            &proxy,
            &$dovecot,
        );
        let certificate = $bench.sandbox.root().join("smtp.der");
        std::fs::write(&certificate, $smtp.certificate_der()).unwrap();
        let (imap, submission) = (proxy.addr().to_string(), $smtp.addr().to_string());
        let certificate = certificate.to_string_lossy().into_owned();
        let vars = [
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", imap.as_str()),
            ("OWL_TEST_SMTP", submission.as_str()),
            ("OWL_TEST_SMTP_CERT", certificate.as_str()),
        ];
        let $daemon = copied(&$bench, &vars).await;
    };
}
pub(crate) use world;

#[tokio::test]
async fn the_signature_requests_are_the_windows_alone() {
    let cid_block = "<div dir=\"ltr\" class=\"gmail_signature\" data-smartmail=\"gmail_signature\">\
                     <img src=\"cid:logo1\" alt=\"Lovelace &amp; Co\"><br>Ada</div>";
    let https_block = "<div class=\"gmail_signature\"><img src=\"https://ci3.googleusercontent.com/a/logo.png\" \
                       alt=\"Lovelace\"><br>Ada L.</div>";
    let small = logo(8, 4, PLUM);
    let older = sent_by_gmail(
        "CAx1@mail.gmail.com",
        "Thu, 01 Oct 2026 09:00:00 +0000",
        cid_block,
        Some(&small),
    );
    let newer = sent_by_gmail(
        "CAx2@mail.gmail.com",
        "Sun, 01 Nov 2026 09:00:00 +0000",
        https_block,
        None,
    );
    world!(bench, daemon, _smtp, |dovecot| {
        dovecot.seed("Sent", &older);
        dovecot.seed("Sent", &newer);
    });
    let account = id("travail");
    let window = daemon.connect(Origin::Window, None).await;
    let cli = daemon.connect(Origin::Cli, None).await;
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;

    // Reprendre: the newest block, its remote logo named, not fetched;
    // "Une autre": the older one, its logo from the mail's own part.
    let newest = window
        .find_gmail_signature(account.clone(), " _AdaLovelace@gmail.com", 0)
        .await
        .unwrap_or_else(|e| panic!("{e}\n{}", daemon.log()));
    assert_eq!(newest.looked_at, 200);
    let found = newest.found.expect("Gmail's newest block");
    assert!(found.html.contains("Ada L."), "{}", found.html);
    assert!(!found.html.contains("Voici"), "{}", found.html);
    assert_eq!(found.remote.len(), 1, "{:?}", found.remote);
    assert_eq!(
        (found.remote[0].name.as_str(), found.remote[0].host.as_str()),
        ("logo.png", "ci3.googleusercontent.com")
    );
    assert_eq!(found.to.as_deref(), Some("Gérard Lenoir"));
    let other = window
        .find_gmail_signature(account.clone(), ADDRESS, found.next)
        .await
        .unwrap()
        .found
        .expect("the older block");
    let data = format!("data:image/png;base64,{}", STANDARD.encode(&small));
    assert!(other.html.contains(&data), "{}", other.html);
    assert!(other.remote.is_empty() && other.date < found.date);
    assert!(other.plain.contains("Lovelace & Co"), "{}", other.plain);
    let none = window
        .find_gmail_signature(account.clone(), ADDRESS, other.next)
        .await
        .unwrap();
    assert_eq!(none.found, None);
    // An address the account does not send from.
    let elsewhere = refused(
        &window,
        Request::Settings(SettingsRequest::FindGmailSignature {
            account: account.clone(),
            address: BOB.to_owned(),
            skip: 0,
        }),
    )
    .await;
    assert_eq!(elsewhere.code, "bad_request", "{}", elsewhere.words);

    // A fetched image in 512 KiB pieces (two), the HTML in one; kept.
    let mut heavy = logo(4, 4, PLUM);
    heavy.resize(700 * 1024, 0);
    let pieces: Vec<&[u8]> = heavy.chunks(512 * 1024).collect();
    assert_eq!(pieces.len(), 2);
    let first = window
        .signature_bytes(account.clone(), None, STANDARD.encode(pieces[0]), false)
        .await
        .unwrap();
    assert_eq!(first.size, 512 * 1024);
    let whole = window
        .signature_bytes(
            account.clone(),
            Some(first.staged),
            STANDARD.encode(pieces[1]),
            true,
        )
        .await
        .unwrap();
    assert_eq!(
        (whole.staged, whole.size),
        (first.staged, heavy.len() as u64)
    );
    let html = "<p><img src=\"cid:image1@hocus-owl\" alt=\"Ondine\"><br>Ada</p>";
    let html_piece = window
        .signature_bytes(account.clone(), None, STANDARD.encode(html), true)
        .await
        .unwrap();
    let kept = window
        .set_signature(
            account.clone(),
            ADDRESS,
            None,
            Some(html_piece.staged),
            vec![SignatureImageLine {
                src: PICKED.to_owned(),
                from: SignatureImageFrom::Staged {
                    staged: first.staged,
                },
            }],
        )
        .await
        .unwrap_or_else(|e| panic!("{e}\n{}", daemon.log()));
    assert_eq!(kept.images, 1);
    assert!(kept.text.contains("Ondine") && kept.text.contains("Ada"));
    let folder = owl_store::signature_dir(&bench.store_dir("travail"), ADDRESS);
    let files = || -> Vec<(String, u64)> {
        let mut files: Vec<(String, u64)> = std::fs::read_dir(&folder)
            .map(|d| {
                d.map(|e| {
                    let e = e.unwrap();
                    let size = e.metadata().unwrap().len();
                    (e.file_name().to_string_lossy().into_owned(), size)
                })
                .collect()
            })
            .unwrap_or_default();
        files.sort();
        files
    };
    assert!(
        files()
            .iter()
            .any(|(name, size)| name.ends_with(".png") && *size == heavy.len() as u64),
        "{:?}",
        files()
    );
    // Taken: the same pieces are not there twice.
    let again = refused(
        &window,
        Request::Settings(SettingsRequest::SetSignature {
            account: account.clone(),
            address: ADDRESS.to_owned(),
            html: Some(html.to_owned()),
            html_staged: None,
            images: vec![SignatureImageLine {
                src: PICKED.to_owned(),
                from: SignatureImageFrom::Staged {
                    staged: first.staged,
                },
            }],
        }),
    )
    .await;
    assert_eq!(again.code, "bad_request", "{}", again.words);
    // A piece over 512 KiB, or not base64.
    for piece in [STANDARD.encode(vec![0u8; 512 * 1024 + 1]), "%%".to_owned()] {
        let problem = refused(
            &window,
            Request::Settings(SettingsRequest::SignatureBytes {
                account: account.clone(),
                staged: None,
                piece,
                last: true,
            }),
        )
        .await;
        assert_eq!(problem.code, "bad_request", "{}", problem.words);
    }

    // "Image…": the file named by its path, read by the background
    // process; a file that is no image refused in words.
    let chosen = bench.sandbox.root().join("logo ondine.png");
    std::fs::write(&chosen, logo(6, 3, PLUM)).unwrap();
    let image = |path: &std::path::Path| SignatureImageLine {
        src: PICKED.to_owned(),
        from: SignatureImageFrom::Path {
            path: path.to_owned(),
        },
    };
    let kept = window
        .set_signature(
            account.clone(),
            ADDRESS,
            Some(html.to_owned()),
            None,
            vec![image(&chosen)],
        )
        .await
        .unwrap();
    assert_eq!(kept.images, 1);
    // The heavy image the new HTML no longer names is gone.
    let now = files();
    assert_eq!(now.len(), 2, "{now:?}");
    assert!(now.iter().all(|(_, size)| *size < 1024), "{now:?}");
    let config = std::fs::read_to_string(bench.paths.config_file()).unwrap();
    assert!(config.contains("Ondine"), "{config}");
    let text = bench.sandbox.root().join("notes.txt");
    std::fs::write(&text, "pas une image").unwrap();
    let not_image = refused(
        &window,
        Request::Settings(SettingsRequest::SetSignature {
            account: account.clone(),
            address: ADDRESS.to_owned(),
            html: Some(html.to_owned()),
            html_staged: None,
            images: vec![image(&text)],
        }),
    )
    .await;
    assert_eq!(not_image.code, "bad_file", "{}", not_image.words);

    // The command line and an agent reach none of it; nothing changed.
    let theirs = [
        Request::Settings(SettingsRequest::FindGmailSignature {
            account: account.clone(),
            address: ADDRESS.to_owned(),
            skip: 0,
        }),
        Request::Settings(SettingsRequest::SignatureBytes {
            account: account.clone(),
            staged: None,
            piece: STANDARD.encode(b"x"),
            last: true,
        }),
        Request::Settings(SettingsRequest::SetSignature {
            account: account.clone(),
            address: ADDRESS.to_owned(),
            html: Some("<p>Pirate</p>".to_owned()),
            html_staged: None,
            images: vec![image(&chosen)],
        }),
        Request::Settings(SettingsRequest::SetSignature {
            account: account.clone(),
            address: ADDRESS.to_owned(),
            html: None,
            html_staged: None,
            images: Vec::new(),
        }),
    ];
    for client in [&cli, &agent] {
        for request in theirs.clone() {
            let problem = refused(client, request.clone()).await;
            assert_eq!(
                problem.code, "not_allowed",
                "{request:?}: {}",
                problem.words
            );
        }
    }
    assert_eq!(files(), now);

    // Back to text: the HTML and its images forgotten.
    let text = window
        .set_signature(account.clone(), ADDRESS, None, None, Vec::new())
        .await
        .unwrap();
    assert_eq!(text.images, 0);
    assert!(!folder.exists());
    let log = daemon.log();
    assert!(!log.contains("gerard@client.example"), "{log}");
    assert!(!log.contains("logo ondine"), "{log}");
    daemon.stop().await;
}

/// `request`'s events, up to the barrier's: a paint of a mail no request
/// names, which answers `unknown_doc`.
pub(crate) async fn ask(reader: &mut Reader, request: owl_reader::Request) -> Vec<Event> {
    const BARRIER: u64 = u64::MAX;
    reader.send(&request).await.unwrap();
    reader
        .send(&owl_reader::Request::Paint {
            doc: BARRIER,
            y: 0.0,
            height: 1.0,
        })
        .await
        .unwrap();
    let mut events = Vec::new();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(20), reader.next())
            .await
            .expect("the reader answered in time")
            .expect("the reader runs");
        match event {
            Event::Error {
                doc: Some(BARRIER),
                code: ErrorCode::UnknownDoc,
            } => return events,
            event => events.push(event),
        }
    }
}

fn namespace(pid: &str) -> String {
    std::fs::read_link(format!("/proc/{pid}/ns/net"))
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

/// The pixel at (`x`, `y`) of tiles drawn at a scale of 1.
pub(crate) fn pixel(tiles: &[Tile], x: u32, y: u32) -> [u8; 3] {
    let tile = tiles
        .iter()
        .find(|t| (t.y..t.y + t.h).contains(&y))
        .expect("a tile there");
    let at = (((y - tile.y) * tile.w + x) * 4) as usize;
    [tile.rgba[at], tile.rgba[at + 1], tile.rgba[at + 2]]
}

#[tokio::test]
async fn a_signature_with_a_logo_shows_in_our_reader_and_fetches_nothing() {
    world!(bench, daemon, smtp, |_dovecot| {});
    let account = id("travail");
    let window = daemon.connect(Origin::Window, None).await;
    let chosen = bench.sandbox.root().join("ondine.png");
    let logo = logo(48, 24, PLUM);
    std::fs::write(&chosen, &logo).unwrap();
    window
        .set_signature(
            account.clone(),
            ADDRESS,
            Some(format!(
                "<p><img src=\"{PICKED}\" alt=\"Ondine\"><br>Ada Lovelace · \
                 <a href=\"https://ondine.example/devis\">nos devis</a></p>"
            )),
            None,
            vec![SignatureImageLine {
                src: PICKED.to_owned(),
                from: SignatureImageFrom::Path { path: chosen },
            }],
        )
        .await
        .unwrap_or_else(|e| panic!("{e}\n{}", daemon.log()));

    let opened = window
        .draft_open(account.clone(), DraftMode::New, None, None, None, None)
        .await
        .unwrap();
    let draft = DraftId(opened.draft);
    window
        .draft_save(
            account.clone(),
            draft,
            DraftFieldsLine {
                to: vec![Person {
                    name: None,
                    address: BOB.to_owned(),
                }],
                subject: "Le devis".to_owned(),
                text: "Voici le devis.".to_owned(),
                signed: true,
                ..DraftFieldsLine::default()
            },
        )
        .await
        .unwrap();
    let sending = window.send(account.clone(), draft).await.unwrap();
    assert_eq!(sending.state, OutboxState::Held);
    let deadline = Instant::now() + PATIENCE;
    while smtp.messages().is_empty() {
        assert!(Instant::now() < deadline, "never sent\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let received = smtp.messages();
    assert_eq!(received.len(), 1);
    let display = owl_mime::display(&received[0].bytes).expect("it parses");
    let html = display.html.clone().expect("an HTML part");

    // Its plain part says the signature in words: the image by its alt,
    // the link by its address.
    let plain = display.text.clone().expect("a plain part");
    let signature = plain
        .split_once("-- \n")
        .or_else(|| plain.split_once("-- \r\n"))
        .map(|(_, s)| s)
        .unwrap_or_else(|| panic!("no `-- ` in {plain:?}"));
    assert!(signature.starts_with("[Ondine]"), "{plain:?}");
    assert!(
        signature.contains("nos devis <https://ondine.example/devis>"),
        "{plain:?}"
    );
    // The logo is the mail's own inline part, named once by the HTML.
    assert_eq!(display.parts.len(), 1, "{html}");
    let (content_id, bytes) = &display.parts[0];
    assert_eq!(bytes, &logo);
    assert_eq!(
        html.matches(&format!("cid:{content_id}")).count(),
        1,
        "{html}"
    );

    // Opened in our reader: the logo drawn from that part, nothing asked
    // of the network, from a namespace of its own when it has one.
    let mut reader = Reader::start(&owl_bench::ours(owl_reader::PROGRAM))
        .await
        .unwrap_or_else(|e| panic!("the reader did not start: {e}"));
    if reader.isolation() == Isolation::Namespaces {
        let pid = reader.id().expect("the reader runs").to_string();
        assert_ne!(namespace(&pid), namespace("self"));
    }
    let events = ask(
        &mut reader,
        owl_reader::Request::Load(Load {
            doc: 1,
            body: Body::Html(html),
            parts: display.parts.clone(),
            images: Vec::new(),
            width: 656,
            scale: 1.0,
            theme: Theme::Light,
            plain: false,
            text_says: "le texte dit {domain}".to_owned(),
            history: None,
        }),
    )
    .await;
    let [Event::LaidOut(laid)] = events.as_slice() else {
        panic!("not laid out: {events:?}");
    };
    assert!(laid.remote.is_empty(), "{:?}", laid.remote);
    assert!(
        laid.links
            .iter()
            .any(|l| l.target == "https://ondine.example/devis"),
        "{:?}",
        laid.links
    );
    let image = laid
        .tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .find(|n| n.role() == Role::Image && n.label() == Some("Ondine"))
        .and_then(|n| n.bounds())
        .unwrap_or_else(|| panic!("no logo in {:?}", laid.tree));
    // Its own size, which only its bytes give: no width or height in the
    // HTML.
    assert_eq!(
        ((image.x1 - image.x0).round(), (image.y1 - image.y0).round()),
        (48.0, 24.0)
    );
    let tiles: Vec<Tile> = ask(
        &mut reader,
        owl_reader::Request::Paint {
            doc: 1,
            y: 0.0,
            height: laid.height,
        },
    )
    .await
    .into_iter()
    .map(|e| match e {
        Event::Tile(tile) => tile,
        other => panic!("not a tile: {other:?}"),
    })
    .collect();
    let (cx, cy) = (
        ((image.x0 + image.x1) / 2.0) as u32,
        ((image.y0 + image.y1) / 2.0) as u32,
    );
    assert_eq!(pixel(&tiles, cx, cy), PLUM);
    daemon.stop().await;
}
