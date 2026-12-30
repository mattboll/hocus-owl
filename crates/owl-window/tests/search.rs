//! Search (window-reading.md, section 7) on the world's stores: each
//! operator's chip in both languages, a chip removed, all accounts merged,
//! S22's client by year, the parser's refusals with their spans, and the
//! same results offline, the bench's proxy refusing every connection.

use owl_bench::{FakeGoa, Gmail, GoaAccount, Locale, Proxy};
use owl_config::{Presence, SignInMethod};
use owl_link::{Client, Hello, Speaker, SyncState};
use owl_query::{Clock, Day};
use owl_window::desktop::Desktop;
use owl_window::search::{self, Group, Item, Msg, Scope};
use owl_window::theme::Scheme;
use owl_window::{Message, Window};
use owl_words::Lang;

use crate::common::{Bench, id, run, travail_window};
use crate::driven::{Driven, shows};

const FR: Lang = Lang::French;
const EN: Lang = Lang::English;

/// What each part of `query` says in its chip, in `lang`: "label value".
fn chips(lang: Lang, query: &str) -> Vec<String> {
    let clock = Clock::new(Day::new(2026, 11, 26).unwrap());
    let query = owl_query::parse(query, clock).unwrap();
    query
        .parts()
        .into_iter()
        .map(|part| {
            let chip = search::chip(lang, part);
            match chip.label {
                Some(label) => format!("{label} {}", chip.value),
                None => chip.value,
            }
        })
        .collect()
}

#[test]
fn each_operator_s_chip_in_both_languages() {
    let query = "devis fact* \"revue de sprint\" -ritter from:thermia to:helene \
                 subject:\"compte rendu\" filename:pdf label:clients has:attachment is:unread \
                 is:read in:inbox in:sent in:drafts in:trash in:spam in:anywhere";
    assert_eq!(
        chips(FR, query),
        [
            "devis",
            "fact…",
            "« revue de sprint »",
            "sauf ritter",
            "de thermia",
            "à helene",
            "objet compte rendu",
            "fichier pdf",
            "libellé clients",
            "avec pièce jointe",
            "non lus",
            "lus",
            "dans la boîte",
            "envoyés",
            "brouillons",
            "corbeille",
            "spam",
            "partout",
        ]
        .map(nbsp_fr)
    );
    assert_eq!(
        chips(EN, query),
        [
            "devis",
            "fact…",
            "“revue de sprint”",
            "except ritter",
            "from thermia",
            "to helene",
            "subject compte rendu",
            "file pdf",
            "label clients",
            "with attachment",
            "unread",
            "read",
            "in the inbox",
            "sent",
            "drafts",
            "trash",
            "spam",
            "anywhere",
        ]
    );
    let dates = "before:2024 after:mars 2023 before:05/03/2024 after:aujourd'hui \
                 before:hier -from:ritter older_than:7d newer_than:2w older_than:1m newer_than:3y";
    assert_eq!(
        chips(FR, dates),
        [
            "avant 2024",
            "depuis mars 2023",
            "avant le 5 mars 2024",
            "depuis aujourd’hui",
            "avant hier",
            "sauf de ritter",
            "il y a plus de 7 jours",
            "depuis moins de 2 semaines",
            "il y a plus de 1 mois",
            "depuis moins de 3 ans",
        ]
    );
    assert_eq!(
        chips(EN, dates),
        [
            "before 2024",
            "since March 2023",
            "before 5 March 2024",
            "since today",
            "before yesterday",
            "except from ritter",
            "older than 7 days",
            "newer than 2 weeks",
            "older than 1 month",
            "newer than 3 years",
        ]
    );
}

/// French quotes as the catalogue writes them: narrow no-break spaces
/// inside.
fn nbsp_fr(words: &str) -> String {
    words.replace("« ", "«\u{202f}").replace(" »", "\u{202f}»")
}

/// `text` typed in the header's field and run, its results read.
async fn search(window: &mut Window, text: &str) {
    let _ = window.update(Message::Search(Msg::Input(text.to_owned())));
    let task = window.update(Message::Search(Msg::Run));
    run(window, task).await;
}

async fn send(window: &mut Window, msg: Msg) {
    let task = window.update(Message::Search(msg));
    run(window, task).await;
}

fn shown(window: &Window) -> &search::Shown {
    window.search().shown().expect("a search shown")
}

/// The results' groups, as their headers say them, and their rows' count.
fn groups(window: &Window) -> Vec<(String, usize)> {
    let shown = shown(window);
    let mut out: Vec<(String, usize)> = Vec::new();
    for item in shown.items() {
        match item {
            Item::Group(Group::Year(year)) => out.push((year.to_string(), 0)),
            Item::Group(Group::Days(days)) => out.push((format!("{days:?}"), 0)),
            Item::Row(_) => out.last_mut().expect("a header first").1 += 1,
        }
    }
    out
}

#[tokio::test]
async fn the_client_by_year_with_counts_and_a_word_found_in_a_pdf() {
    let bench = Bench::new();
    bench.seed_search_world();
    let mut window = travail_window(&bench, FR, Scheme::Light).await;
    search(&mut window, "vauquois").await;
    let s = shown(&window);
    assert!(s.done());
    // Her return today, then 2018, 2017 and 2016 counted (S22).
    assert_eq!(
        groups(&window),
        [
            ("Today".to_owned(), 1),
            ("2018".to_owned(), 2),
            ("2017".to_owned(), 4),
            ("2016".to_owned(), 2),
        ]
    );
    assert_eq!(
        s.years().iter().map(|(y, n)| (*y, *n)).collect::<Vec<_>>(),
        [(2016, 2), (2017, 4), (2018, 2)]
    );
    assert_eq!((s.hits().len(), s.messages()), (9, 9));
    assert!(shows(&window, "9 conversations"));
    assert!(shows(&window, "4 conversations"), "2017's count");
    assert!(shows(&window, "9 messages"));

    // A word only the quote's PDF holds: the row says where.
    search(&mut window, "inventaire").await;
    let s = shown(&window);
    let hit = s.hits()[0];
    assert_eq!(s.hits().len(), 1);
    let found = s.found(&hit).expect("found in its PDF");
    assert_eq!(found.name.as_deref(), Some("devis-stocks.pdf"));
    assert!(shows(&window, "trouvé dans le texte de devis-stocks.pdf"));

    // Opened, the reader's excerpt has what it needs.
    send(&mut window, Msg::Press(hit.id())).await;
    let (query, found) = window.search().opened_found().expect("the excerpt's data");
    assert_eq!(found.name.as_deref(), Some("devis-stocks.pdf"));
    let pieces = search::excerpt::excerpt("Inventaire en temps reel", query).unwrap();
    assert!(pieces[0].marked);
    assert_eq!(
        window.opened().map(|(account, _)| account),
        Some(id("travail"))
    );
}

#[tokio::test]
async fn removing_a_chip_runs_the_query_without_it_and_the_last_clears_it() {
    let bench = Bench::new();
    bench.seed_search_world();
    let mut window = travail_window(&bench, FR, Scheme::Light).await;
    search(&mut window, "vauquois  has:attachment -from:ritter").await;
    let s = shown(&window);
    // The quote, the review and the invoice: the PDFs of 2016–2018.
    assert_eq!(s.hits().len(), 4);
    let span = s.query.as_ref().unwrap().parts()[1].span.clone();
    assert_eq!(&s.text[span.clone()], "has:attachment");

    send(&mut window, Msg::Remove(span)).await;
    let s = shown(&window);
    assert_eq!(s.text, "vauquois -from:ritter");
    assert_eq!(window.search().draft(), "vauquois -from:ritter");
    assert_eq!(s.hits().len(), 8, "all but Paul Ritter's");

    let parts: Vec<owl_query::Part> = s
        .query
        .as_ref()
        .unwrap()
        .parts()
        .into_iter()
        .cloned()
        .collect();
    send(&mut window, Msg::Remove(parts[1].span.clone())).await;
    assert_eq!(shown(&window).text, "vauquois");
    let span = shown(&window).query.as_ref().unwrap().parts()[0]
        .span
        .clone();
    send(&mut window, Msg::Remove(span)).await;
    assert!(!window.search().is_shown(), "the last chip clears it");
    assert_eq!(window.search().draft(), "");

    // Escape, without a conversation open, goes back to the inbox.
    search(&mut window, "vauquois").await;
    send(&mut window, Msg::Key(search::Key::Next)).await;
    assert!(window.search().opened().is_some());
    send(&mut window, Msg::Key(search::Key::Escape)).await;
    assert!(window.search().is_shown() && window.search().opened().is_none());
    send(&mut window, Msg::Key(search::Key::Escape)).await;
    assert!(!window.search().is_shown());
}

#[tokio::test]
async fn all_accounts_merge_newest_first_and_name_their_account() {
    let bench = Bench::new();
    bench.seed_search_world();
    let mut window = travail_window(&bench, EN, Scheme::Dark).await;
    search(&mut window, "devis").await;
    let travail = shown(&window).hits().len();
    assert!(travail > 0);

    send(&mut window, Msg::Scope(Scope::All)).await;
    let s = shown(&window);
    assert!(s.done());
    let names: Vec<String> = s.accounts.iter().map(|a| a.target.name.clone()).collect();
    // Travail shown first, then the others; Léo's on its school's server.
    assert_eq!(names, ["Travail", "Perso", "Léo"]);
    let dates: Vec<i64> = s.hits().iter().map(|h| h.date).collect();
    assert!(dates.is_sorted_by(|a, b| a >= b), "newest first: {dates:?}");
    let from = |account: &str| {
        s.hits()
            .iter()
            .filter(|h| s.account(h).is_some_and(|t| t.name == account))
            .count()
    };
    assert_eq!(from("Travail"), travail);
    assert_eq!(from("Perso"), 1, "the gutter's quote");
    assert!(shows(&window, "all accounts"));

    // Another account shown: a search of all accounts stays so.
    let task = window.update(Message::Sidebar(owl_window::sidebar::Message::Room(id(
        "perso",
    ))));
    run(&mut window, task).await;
    assert_eq!(shown(&window).scope, Scope::All);
    send(&mut window, Msg::Scope(Scope::Account(id("perso")))).await;
    assert_eq!(shown(&window).hits().len(), 1);
}

/// The conversations `text` finds, by their newest message.
async fn found(window: &mut Window, text: &str) -> std::collections::BTreeSet<i64> {
    search(window, text).await;
    let s = shown(window);
    assert!(s.done(), "{text}");
    s.hits().iter().map(|h| h.newest.0).collect()
}

/// OR finds what either finds (gmail-misses.md section 2): the chips say
/// "ou" between its parts, a group between brackets; a chip's ✕ inside
/// the group takes the OR it leaves dangling.
#[tokio::test]
async fn or_finds_either_and_its_chips_say_ou() {
    let bench = Bench::new();
    bench.seed_search_world();
    let mut window = travail_window(&bench, FR, Scheme::Light).await;
    let devis = found(&mut window, "devis").await;
    let facture = found(&mut window, "facture").await;
    assert!(!devis.is_empty() && !facture.is_empty() && devis != facture);
    let either = found(&mut window, "devis OR facture").await;
    assert_eq!(either, &devis | &facture);
    assert_eq!(found(&mut window, "{devis facture}").await, either);
    let vauquois = found(&mut window, "vauquois").await;
    let grouped = found(&mut window, "vauquois (devis OR facture)").await;
    assert_eq!(grouped, &vauquois & &either);
    assert!(shows(&window, "ou"));

    let s = shown(&window);
    let span = s.query.as_ref().unwrap().parts()[1].span.clone();
    assert_eq!(&s.text[span.clone()], "devis");
    send(&mut window, Msg::Remove(span)).await;
    assert_eq!(shown(&window).text, "vauquois (facture)");
    let without_devis: std::collections::BTreeSet<_> =
        shown(&window).hits().iter().map(|h| h.newest.0).collect();
    assert_eq!(without_devis, &vauquois & &facture);
}

#[test]
fn a_group_s_chips_sit_between_brackets_with_ou_between_choices() {
    let clock = Clock::new(Day::new(2026, 11, 26).unwrap());
    let said = |query: &str| -> Vec<String> {
        let query = owl_query::parse(query, clock).unwrap();
        search::pieces(FR, &query)
            .into_iter()
            .map(|piece| match piece {
                search::Piece::Chip(chip) => match chip.label {
                    Some(label) => format!("{label} {}", chip.value),
                    None => chip.value,
                },
                search::Piece::Or => "ou".to_owned(),
                search::Piece::Except => "sauf".to_owned(),
                search::Piece::Open => "(".to_owned(),
                search::Piece::Close => ")".to_owned(),
            })
            .collect()
    };
    assert_eq!(said("a b OR c"), ["a", "(", "b", "ou", "c", ")"]);
    assert_eq!(said("(a b) OR c"), ["(", "a", "b", ")", "ou", "c"]);
    assert_eq!(said("from:{amy david}"), ["de amy", "ou", "de david"]);
    assert_eq!(said("a -(b OR c)"), ["a", "sauf", "(", "b", "ou", "c", ")"]);
    assert_eq!(said("-x y"), ["sauf x", "y"]);
}

#[tokio::test]
async fn an_unclosed_parenthesis_and_an_impossible_date_give_their_words_and_spans() {
    let bench = Bench::new();
    bench.seed_search_world();
    let mut window = travail_window(&bench, FR, Scheme::Light).await;

    search(&mut window, "devis (facture").await;
    let error = shown(&window).query.clone().unwrap_err();
    assert_eq!(error.span, 6..14);
    assert_eq!(
        error.problem,
        owl_query::Problem::Unclosed(owl_query::Bracket::Parenthesis)
    );
    assert!(shows(&window, "Pas lancée"));
    let words = error.problem.words(FR);
    assert_eq!(words, "Une parenthèse n’est pas fermée.");
    assert!(shows(&window, &words));
    // The operators' list, under the error.
    assert!(shows(&window, "has:attachment filename:pdf"));

    search(&mut window, "facture before:31/02/2024").await;
    let error = shown(&window).query.clone().unwrap_err();
    assert_eq!(error.span, 8.."facture before:31/02/2024".len());
    let words = error.problem.words(FR);
    assert!(words.ends_with("31/02/2024 n’est pas une date."), "{words}");
    assert!(shows(&window, &words));
    assert_eq!(
        error.problem.words(EN),
        "before: needs a date such as 2024-03-05, 05/03/2024, mars 2024 or 2024; 31/02/2024 is \
         not a date."
    );

    // Nothing found: its words, and the operators' list.
    search(&mut window, "zeppelin").await;
    assert!(shows(&window, &owl_words::search::nothing(FR, "zeppelin")));
    assert!(shows(&window, "older_than: newer_than:"));
}

const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
const ADDRESS: &str = "_adalovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";

/// Offline (S23): the account's copy done on the bench, up to date and
/// idling, then the network gone (every connection cut, new ones
/// refused): the account says so (#84), and the window searches its store
/// the same.
#[tokio::test]
async fn offline_it_searches_the_same() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "world/travail-vauquois");
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let _daemon = bench.start_daemon_on(&bus, &proxy).await;
    let hello = Hello::new(Speaker::Cli);
    let client = Client::connect(&bench.paths.socket(), hello).await.unwrap();
    client
        .add_account(
            "Travail",
            ADDRESS,
            SignInMethod::Goa,
            Presence::Notify,
            None,
        )
        .await
        .unwrap();
    client.start_copy(id("travail")).await.unwrap();
    let log = bench.sandbox.root().join("daemon-1.log");
    let deadline = std::time::Instant::now() + crate::driven::PATIENCE;
    let mut seen = Vec::new();
    loop {
        let status = client.status().await.unwrap();
        let sync = status.accounts[0].sync.clone().unwrap();
        let now = (sync.state, sync.copy.phase, sync.words.clone());
        if seen.last() != Some(&now) {
            seen.push(now);
        }
        if sync.state == SyncState::UpToDate && sync.copy.phase == owl_link::Phase::Done {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "never copied: {seen:#?}\n{}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    let mut w = Driven::start(&bench, &bench.paths.socket(), Desktop::none());
    let state = |w: &Window| w.state(&id("travail")).map(|s| (s.state, s.copy.phase));
    w.until("Travail's store open", |w| {
        w.store(&id("travail")).is_some()
    })
    .await;
    w.until("Travail copied", |w| {
        state(w) == Some((SyncState::UpToDate, owl_link::Phase::Done))
    })
    .await;
    let results = |w: &Window| {
        let s = w.search().shown()?;
        s.done().then(|| {
            s.hits()
                .iter()
                .map(|h| (h.date, h.newest, h.chips))
                .collect::<Vec<_>>()
        })
    };
    w.update(Message::Search(Msg::Input("vauquois".to_owned())));
    w.update(Message::Search(Msg::Run));
    w.until("the search online", |w| results(w).is_some()).await;
    let online = results(&w.window).unwrap();
    assert_eq!(online.len(), 7);

    // In the train: the network goes while the account idles.
    drop(client);
    let deadline = std::time::Instant::now() + crate::driven::PATIENCE;
    while !proxy.commands().iter().any(|c| c.verb == "IDLE") {
        assert!(std::time::Instant::now() < deadline, "never idling");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    proxy.refuse(true);
    proxy.cut();
    let cut_at = std::time::Instant::now();
    w.until("Travail offline", |w| {
        state(w).is_some_and(|(s, _)| s == SyncState::Offline)
    })
    .await;
    // At once, not at the next catch-up (#84).
    assert!(
        cut_at.elapsed() < std::time::Duration::from_secs(5),
        "offline after {:?}",
        cut_at.elapsed()
    );
    w.update(Message::Search(Msg::Clear));
    w.update(Message::Search(Msg::Input("vauquois".to_owned())));
    w.update(Message::Search(Msg::Run));
    w.until("the search offline", |w| results(w).is_some())
        .await;
    assert_eq!(results(&w.window).unwrap(), online);
}

/// Under "Tous les comptes", a result of another account opens in the
/// reader with its own account.
#[tokio::test]
async fn a_result_of_another_account_opens_in_the_reader() {
    let bench = Bench::new();
    bench.seed_search_world();
    let mut window = travail_window(&bench, FR, Scheme::Light).await;
    search(&mut window, "devis").await;
    send(&mut window, Msg::Scope(Scope::All)).await;
    let s = shown(&window);
    let perso = *s
        .hits()
        .iter()
        .find(|h| s.account(h).is_some_and(|t| t.id == id("perso")))
        .expect("Perso's quote");
    send(&mut window, Msg::Press(perso.id())).await;
    let (account, opened) = window.opened().expect("a result open");
    assert_eq!(account, id("perso"));
    assert_eq!(opened.conversation, perso.conversation);
    assert_eq!(
        window.current(),
        Some(&id("travail")),
        "the account shown stays"
    );
    let shown = window
        .reader()
        .shown()
        .expect("the reader follows the search");
    assert_eq!(
        (shown.account.clone(), shown.conversation),
        (id("perso"), perso.conversation)
    );
}

/// A result found only in its PDF's text: the reader shows the text
/// around the word, asked of the background process, the word marked.
#[tokio::test]
async fn a_result_found_in_a_pdf_shows_its_excerpt_in_the_reader() {
    use crate::common::world_boot;
    use crate::reader::reader_desktop;

    let mut bench = Bench::new();
    bench.seed_search_world();
    let _daemon = bench.start_daemon().await;
    let (desktop, _, _) = reader_desktop(&bench);
    let boot = world_boot(&bench, "travail", FR, desktop);
    let socket = bench.paths.socket();
    let mut w = Driven::boot(&bench, Some(&socket), boot);
    w.until("Travail's store and a reader", |w| {
        w.store(&id("travail")).is_some() && w.reader().pid().is_some()
    })
    .await;
    // The background process reads the attachments' text again as it
    // starts (its extractor's, not the seeded one): the search waits.
    let query =
        owl_query::parse("inventaire", Clock::new(Day::new(2026, 11, 26).unwrap())).unwrap();
    let deadline = std::time::Instant::now() + crate::driven::PATIENCE;
    loop {
        let store = owl_store::Reader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
        if !store.searched(&query, None).unwrap().entries.is_empty() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the PDF's text never read"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    w.update(Message::Search(Msg::Input("inventaire".to_owned())));
    w.update(Message::Search(Msg::Run));
    let found = |w: &Window| {
        let s = w.search().shown()?;
        let hit = *s.hits().first()?;
        s.found(&hit).map(|_| hit)
    };
    w.until("the quote found in its PDF", |w| found(w).is_some())
        .await;
    let hit = found(&w.window).unwrap();
    w.update(Message::Search(Msg::Press(hit.id())));
    w.until("its excerpt", |w| {
        w.reader().excerpt().is_some_and(|e| e.pieces.is_some())
    })
    .await;
    let excerpt = w.window.reader().excerpt().unwrap();
    assert_eq!(excerpt.name, "devis-stocks.pdf");
    let pieces = excerpt.pieces.as_ref().unwrap();
    let marked: Vec<&str> = pieces
        .iter()
        .filter(|p| p.marked)
        .map(|p| p.text.as_str())
        .collect();
    assert_eq!(marked, ["Inventaire"]);
    assert!(
        pieces.iter().any(|p| p.text.contains("temps reel")),
        "{pieces:?}"
    );
}

/// S21 through the background process's own extractor: Perso's 2023
/// report found by a word of its PDF only, which the row names.
#[tokio::test]
async fn s21_finds_the_report_by_its_pdf_s_text() {
    let mut bench = Bench::new();
    bench.configure_world();
    let perso = bench.seed_world("perso", "alex.martin@example.com");
    let _daemon = bench.start_daemon().await;
    let clock = Clock::new(Day::new(2026, 11, 26).unwrap());
    let query = owl_query::parse("énergétique has:attachment before:2024", clock).unwrap();
    let deadline = std::time::Instant::now() + crate::driven::PATIENCE;
    let found = loop {
        let store = owl_store::Reader::open(&bench.store_dir("perso"), &id("perso")).unwrap();
        let searched = store.searched(&query, None).unwrap();
        if let Some(entry) = searched.entries.first() {
            let owl_store::EntryKind::Conversation { newest, .. } = entry.kind else {
                panic!("a search does not fold");
            };
            break store.found_in(&query, &[newest]).unwrap();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the report's text never read"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].message, perso[0], "the Thermia report");
    assert_eq!(found[0].name.as_deref(), Some("rapport-visite-2023-03.pdf"));
}
