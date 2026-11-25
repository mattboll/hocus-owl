//! Daily use on the Gmail test account (daily-use.md section 12, #145),
//! run on purpose only, as the rest of `gmail::`: what a notification's
//! buttons record ("Ranger", "Dans 3 h") sent by the sender and read back
//! from a second connection, then their Annuler; pruning on that store,
//! then its check; and a sign-in refused, then given again, with a gesture
//! and a send made meanwhile reaching Gmail once.
//!
//! A refused sign-in is played with a token of the test's own making,
//! which Gmail refuses: GNOME's account is only read, never touched. The
//! one send goes to the test account's own address (`sending::envoyer`
//! refuses any other).
//! Each test ends with the wire's counts free of `EXPUNGE` and `CLOSE`,
//! nothing refused. Nothing here prints the address or a token.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use owl_imap::Server;
use owl_secrets::{Credentials, GoaSignIn, Secret, SignIn, SignInOutcome, Who};
use owl_store::{
    CopyPhase, KEEP_ASKED, PruneAt, PruneCursor, PruneStep, Pruned, RecordState, UndoneHow,
};
use owl_sync::{
    Control, Opener, Outbox, Post, RunSettings, Runner, Schedule, State, Storage, local_day,
};
use owl_types::{Gesture, GestureKind, LATER_LABELS, OutboxState};
use tokio::sync::{mpsc, watch};

use super::gestures::{Account, HEADERS_BUDGET, conversation_mails, owned, sent};
use super::sending::{Letter, SENT_WITHIN, envoyer, subject};
use super::{HOST, PATIENCE, PORT, goa, the_account};
use crate::bench::{DAY, count, facts_account};

/// What a notification's "Dans 3 h" asks: three hours from the minute
/// (the daemon's `said::in_three_hours`).
fn in_three_hours(now: i64) -> i64 {
    now - now.rem_euclid(60) + 3 * 3600
}

/// Two notifications' "Ranger" (Lire et ranger on the messages each
/// shows), then the first one's Annuler, which undoes that record and not
/// the newest: the first mail back in the inbox, unread; the second still
/// archived. Then pruning on that store, a month on, and its check.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn a_notification_s_ranger_and_its_annuler_then_pruning() {
    let account = Account::copied().await;
    let (first, first_ids, _) = conversation_mails("ranger one", 1);
    let (second, second_ids, _) = conversation_mails("ranger two", 1);
    account.append(&[first[0].clone(), second[0].clone()]).await;
    account.catch_up().await;
    let ids = [first_ids[0].clone(), second_ids[0].clone()];
    let msgids = account.msgids(&ids);
    let local = account.local_ids(&ids);
    let back = account.read_back(&msgids).await;
    assert!(back.iter().all(|m| m.inbox() && !m.seen()), "{back:?}");

    let ranger = |at| Gesture::on_messages(GestureKind::Archive, vec![at]);
    let one = account.record(ranger(local[0])).await;
    let two = account.record(ranger(local[1])).await;
    account.send(None).await;
    for id in [one, two] {
        assert_eq!(account.state_of(id).await, RecordState::Done);
    }
    let back = account.read_back(&msgids).await;
    assert!(
        back.iter().all(|m| !m.inbox() && m.seen() && !m.trash),
        "{back:?}"
    );

    // The first notification's Annuler, the second's record newer.
    let UndoneHow::Reversed(undo) = account.undo_record(one).await else {
        panic!("Ranger was sent: its Annuler is a record");
    };
    account.send(None).await;
    assert_eq!(account.state_of(undo).await, RecordState::Done);
    let back = account.read_back(&msgids).await;
    assert!(back[0].inbox() && !back[0].seen(), "{back:?}");
    assert!(!back[1].inbox() && back[1].seen(), "{back:?}");

    // Left as the other: read and archived.
    account.gesture(ranger(local[0])).await;
    account.assert_wire_clean();

    let pruned = prune_a_month_on(&account).await;
    assert!(pruned.records >= 3, "{pruned:?}");
}

/// A notification's "Dans 3 h": Plus tard on its messages, three hours on,
/// under the day's label; then its Annuler: back in the inbox, unread, the
/// label off; the next day, for the sender, the day's label, empty, goes.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn a_notification_s_dans_3_h_and_its_annuler() {
    let account = Account::copied().await;
    let (mails, ids, _) = conversation_mails("dans 3 h", 1);
    account.append(&mails).await;
    account.catch_up().await;
    let msgids = account.msgids(&ids);
    let local = account.local_ids(&ids);

    let until = in_three_hours(chrono::Utc::now().timestamp());
    let day = local_day(until).expect("a day");
    let label = format!("{}/{day}", LATER_LABELS[0]);
    // A day's label another Plus tard holds stays: only one we made goes.
    let there_before = account.lists(&label).await;
    let later = account
        .record(
            Gesture::on_messages(GestureKind::Later, local.clone())
                .until(until)
                .with_label(&label),
        )
        .await;
    account.send(None).await;
    assert_eq!(account.state_of(later).await, RecordState::Done);
    let back = account.read_back(&msgids).await;
    assert!(back[0].labelled(&label) && !back[0].inbox(), "{back:?}");

    let UndoneHow::Reversed(undo) = account.undo_record(later).await else {
        panic!("Dans 3 h was sent: its Annuler is a record");
    };
    account.send(None).await;
    assert_eq!(account.state_of(undo).await, RecordState::Done);
    let back = account.read_back(&msgids).await;
    assert!(
        back[0].inbox() && !back[0].seen() && !back[0].labelled(&label),
        "{back:?}"
    );

    if !there_before {
        let next_day = local_day(until + DAY).expect("a day");
        account.send(Some(next_day)).await;
        assert_eq!(sent(&account.wire, "DELETE"), 1);
        assert!(!account.lists(&label).await, "{label} still on Gmail");
    }

    account
        .gesture(Gesture::on_messages(GestureKind::Archive, local))
        .await;
    account.assert_wire_clean();
}

/// Pruning, as the background process runs it, a month on (every record
/// ended), on the test account's store; then the store's check: every file
/// whole, no message damaged. The copy stopped at its budget: the store is
/// told it is done, as pruning waits for a first copy done.
async fn prune_a_month_on(account: &Account) -> Pruned {
    let journal = |store| count(store, "SELECT count(*) FROM journal");
    let before = journal(&account.store);
    let now = chrono::Utc::now().timestamp() + KEEP_ASKED + DAY;
    let (pruned, checked) = account
        .storage
        .run(move |s| {
            let mut state = s.sync_state()?;
            state.phase = CopyPhase::Done;
            s.set_sync_state(&state)?;
            let follows = i64::MAX;
            let mut total = Pruned::default();
            let mut cursor = PruneCursor::default();
            loop {
                match s.prune_step(PruneAt { now, follows }, cursor)? {
                    PruneStep::Copying => panic!("the copy said done, pruning waits"),
                    PruneStep::Did { pruned, next } => {
                        total.add(&pruned);
                        match next {
                            Some(next) => cursor = next,
                            None => break,
                        }
                    }
                }
            }
            Ok::<_, owl_store::StoreError>((total, s.check()?))
        })
        .await
        .unwrap()
        .unwrap();
    println!(
        "pruned a month on: {pruned:?}; the journal {before} records, then {}; checked {} \
         messages, {} files whole",
        journal(&account.store),
        checked.messages,
        checked.good_blobs
    );
    assert_eq!(checked.altered_blobs, 0, "{checked:?}");
    assert!(checked.damaged.is_empty(), "{checked:?}");
    assert_eq!(journal(&account.store), before - pruned.records);
    pruned
}

/// GNOME's token, or while `refusing`, a token of the test's own making:
/// Gmail refuses it as it refuses a revoked one. GNOME's account is read,
/// never touched.
#[derive(Clone)]
struct Refusing {
    goa: GoaSignIn,
    refusing: Arc<AtomicBool>,
    /// How many made-up tokens were handed out.
    handed: Arc<AtomicU64>,
}

impl SignIn for Refusing {
    async fn credentials(&self, who: &Who<'_>) -> SignInOutcome {
        let outcome = self.goa.credentials(who).await;
        if !self.refusing.load(Ordering::SeqCst) {
            return outcome;
        }
        match outcome {
            SignInOutcome::Credentials(Credentials::OAuth2 {
                user,
                expires,
                renew_at,
                goa_account,
                ..
            }) => {
                self.handed.fetch_add(1, Ordering::SeqCst);
                SignInOutcome::Credentials(Credentials::OAuth2 {
                    user,
                    token: Secret::new("hocus-owl-test-not-a-token"),
                    expires,
                    renew_at,
                    goa_account,
                })
            }
            other => other,
        }
    }
}

/// S4 on Gmail: the account's runner starts with its sign-in refused and
/// says it needs signing in, trying no more; a gesture and a send made
/// meanwhile wait (nothing submitted); GNOME's token again and the user's
/// "Se reconnecter" (`SignedInAgain`): the gesture reaches Gmail, the send
/// is submitted once and found once in All Mail.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn a_sign_in_refused_then_given_again() {
    let account = Account::copied().await;
    let (mails, ids, _) = conversation_mails("sign-in", 1);
    account.append(&mails).await;
    account.catch_up().await;
    let msgids = account.msgids(&ids);
    let local = account.local_ids(&ids);

    let sign_in = Refusing {
        goa: goa(),
        refusing: Arc::new(AtomicBool::new(true)),
        handed: Arc::new(AtomicU64::new(0)),
    };
    let outbox = Outbox::default();
    let post = Post::default();
    let runner = Runner::new(
        Opener::new(
            the_account(&account.address),
            Server::tls(HOST, PORT),
            sign_in.clone(),
            account.wire.clone(),
        ),
        Arc::clone(&account.storage),
        owl_sync::SystemClock,
        RunSettings {
            budget: HEADERS_BUDGET,
            schedule: Schedule::default(),
            account: facts_account(),
        },
    )
    .sending(outbox.clone())
    .owning(watch::channel(owned()).1)
    .submitting(owl_smtp::Server::gmail(), post.clone());
    let (controls, receiver) = mpsc::unbounded_channel();
    let (sender, mut state) = watch::channel(State::Connecting);
    let task = tokio::spawn(async move { runner.run(receiver, &sender).await });
    let refused = tokio::time::timeout(
        PATIENCE,
        state.wait_for(|s| matches!(s, State::NeedsSignIn { .. })),
    )
    .await
    .map(|waited| waited.map(|s| s.clone()));
    assert!(matches!(refused, Ok(Ok(_))), "{:?}", *state.borrow());
    // Its other connection's try, if it was on its way.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let handed = sign_in.handed.load(Ordering::SeqCst);
    println!("needs signing in after {handed} made-up token(s)");

    // Meanwhile, "Ranger" and a send.
    let ranger = account
        .record(Gesture::on_messages(GestureKind::Archive, local.clone()))
        .await;
    outbox.ring();
    let letter = Letter {
        to: true,
        subject: subject("sign-in"),
        ..Letter::default()
    };
    let send = envoyer(&account.address, &account.storage, &post, &letter).await;
    // The hold, and more: nothing goes, nothing signs in again.
    tokio::time::sleep(Duration::from_secs(20)).await;
    assert!(matches!(*state.borrow(), State::NeedsSignIn { .. }));
    assert_eq!(sign_in.handed.load(Ordering::SeqCst), handed, "a loop");
    assert_ne!(account.state_of(ranger).await, RecordState::Done);
    let entry = outbox_state(&account, send.entry).await;
    assert!(
        matches!(entry, OutboxState::Held | OutboxState::Queued),
        "{entry}"
    );
    let smtp: Vec<String> = account
        .wire
        .counts()
        .sent
        .keys()
        .filter(|v| v.starts_with("SMTP"))
        .cloned()
        .collect();
    assert!(smtp.is_empty(), "{smtp:?}");

    // GNOME's token again, and "Se reconnecter".
    sign_in.refusing.store(false, Ordering::SeqCst);
    let given = std::time::Instant::now();
    controls.send(Control::SignedInAgain).expect("the runner");
    let back_up = tokio::time::timeout(
        Duration::from_secs(5 * 60),
        state.wait_for(|s| matches!(s, State::UpToDate | State::Limited { .. })),
    )
    .await
    .map(|waited| waited.map(|s| s.clone()));
    assert!(matches!(back_up, Ok(Ok(_))), "{:?}", *state.borrow());
    let start = std::time::Instant::now();
    while account.state_of(ranger).await != RecordState::Done {
        assert!(start.elapsed() < PATIENCE, "Ranger not sent");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let back = account.read_back(&msgids).await;
    assert!(!back[0].inbox() && back[0].seen(), "{back:?}");
    until_sent(&account, send.entry).await;
    println!("sent {:?} after Se reconnecter", given.elapsed());
    assert_eq!(copies_in_all_mail(&account, &send.message_id).await, 1);
    assert_eq!(sent(&account.wire, "SMTP MESSAGE"), 1, "submitted once");

    let _ = controls.send(Control::Stop);
    tokio::time::timeout(PATIENCE, task)
        .await
        .expect("the runner stops")
        .expect("the runner's task");
    account.assert_wire_clean();
}

async fn outbox_state(account: &Account, entry: owl_types::OutboxId) -> OutboxState {
    account
        .storage
        .run(move |s| s.outbox_entry(entry))
        .await
        .unwrap()
        .unwrap()
        .expect("the entry")
        .state
}

/// Waits until `entry` is sent; how long it took.
async fn until_sent(account: &Account, entry: owl_types::OutboxId) -> Duration {
    let start = std::time::Instant::now();
    loop {
        let state = outbox_state(account, entry).await;
        if state == OutboxState::Sent {
            return start.elapsed();
        }
        assert!(
            !matches!(state, OutboxState::Rejected | OutboxState::Deferred),
            "{state}"
        );
        assert!(start.elapsed() < SENT_WITHIN, "not sent: {state}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// The copies of `message_id` Gmail filed in All Mail, found by
/// `rfc822msgid:` from a second connection, once there is one.
async fn copies_in_all_mail(account: &Account, message_id: &str) -> usize {
    let start = std::time::Instant::now();
    loop {
        let mut session = account.reading().await;
        session.examine(&account.all_mail).await.expect("EXAMINE");
        let uids = session
            .uid_search(&format!("X-GM-RAW \"rfc822msgid:{message_id}\""))
            .await
            .expect("X-GM-RAW");
        let _ = session.logout().await;
        if !uids.is_empty() || start.elapsed() > PATIENCE {
            return uids.len();
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
