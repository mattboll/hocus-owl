//! An account's `sync` object (copy.md section 10): where its runner is,
//! with the store's counts and the budget, in plain words; told to the
//! subscribers at most once a second.

use std::sync::Arc;
use std::time::{Duration, Instant};

use owl_config::Account;
use owl_link::{BudgetStatus, CopyFacts, CopyStatus, Phase, SyncState, SyncStatus};
use owl_store::{CopyPhase, CopyProgress};
use owl_sync::survey::{self, RECENT_DAYS};
use owl_sync::{Clock, Storage, SystemClock};
use tokio::sync::{Notify, watch};

use owl_words::number::{grouped, size};
use owl_words::{Lang, status};

use owl_imap::Wire;
use owl_types::{Reason, SendTrouble};

use super::{Run, Running};
use crate::writer::Writer;

/// Events about an account's sync, at most this often (copy.md section 10).
const REPORT_EVERY: Duration = Duration::from_secs(1);

const DAY: u64 = 24 * 60 * 60;

/// Seconds as days, to the nearest.
fn days(seconds: u64) -> u64 {
    (seconds + DAY / 2) / DAY
}

/// [`reporting`], started again after its own panic, as the account's
/// runner is (#287): a reporter dead by half would leave the state shown
/// frozen. It ends with the runner or the writer.
pub(super) async fn report(
    writer: Arc<Writer>,
    run: watch::Receiver<Running>,
    look_again: Arc<Notify>,
    settings: Account,
    wire: Wire,
    reports: watch::Sender<Option<SyncStatus>>,
) {
    loop {
        let once = reporting(
            writer.clone(),
            run.clone(),
            look_again.clone(),
            settings.clone(),
            wire.clone(),
            &reports,
        );
        if crate::tasks::caught(once).await.is_some() {
            return;
        }
        tracing::error!(account = %settings.id, "the account's report panicked: started again");
        tokio::time::sleep(REPORT_EVERY).await;
    }
}

/// Tells `reports` the account's sync whenever its runner or its store
/// moved, at most once a second.
async fn reporting(
    writer: Arc<Writer>,
    mut run: watch::Receiver<Running>,
    look_again: Arc<Notify>,
    settings: Account,
    wire: Wire,
    reports: &watch::Sender<Option<SyncStatus>>,
) {
    let mut seq = writer.seq();
    loop {
        seq.borrow_and_update();
        let now = run.borrow_and_update().clone();
        let Some((status, took)) = measured_status(&writer, &now, &settings, &wire).await else {
            return;
        };
        // On a large account the counts take the writer a while: they
        // never take it more than a tenth of its time. Their own time, not
        // their wait behind the copy's writes, nor the machine's load: that
        // would space the reports by seconds for nothing.
        let rest = REPORT_EVERY.max(took * 10);
        reports.send_if_modified(|told| {
            let changed = told.as_ref() != Some(&status);
            *told = Some(status);
            changed
        });
        tokio::time::sleep(rest).await;
        tokio::select! {
            changed = run.changed() => if changed.is_err() { return },
            changed = seq.changed() => if changed.is_err() { return },
            () = look_again.notified() => {}
        }
    }
}

/// The link's `sync` object (copy.md section 10): the runner's state with
/// the store's counts and the budget. `None` once the writer has stopped.
pub async fn sync_status(
    writer: &Writer,
    running: &Running,
    settings: &Account,
    wire: &Wire,
) -> Option<SyncStatus> {
    measured_status(writer, running, settings, wire)
        .await
        .map(|(status, _)| status)
}

/// [`sync_status`], and how long its counts took the writer.
async fn measured_status(
    writer: &Writer,
    running: &Running,
    settings: &Account,
    wire: &Wire,
) -> Option<(SyncStatus, Duration)> {
    let run = &running.run;
    let now = SystemClock.now();
    let since = now - RECENT_DAYS * 24 * 60 * 60;
    let ((state, progress, spent), took) = Storage::run(writer, move |s| {
        let counting = Instant::now();
        let counts = (s.sync_state(), s.copy_progress(since), s.spent_bytes(now));
        (counts, counting.elapsed())
    })
    .await
    .ok()?;
    let account = &settings.id;
    let state = state
        .inspect_err(|e| tracing::error!(%account, error = %e, "reading the copy's state"))
        .unwrap_or_default();
    let progress = progress
        .inspect_err(|e| tracing::error!(%account, error = %e, "measuring the copy"))
        .unwrap_or_default();
    let spent = spent
        .inspect_err(|e| tracing::error!(%account, error = %e, "reading the budget's ledger"))
        .unwrap_or(0);
    let facts: Option<CopyFacts> = state
        .survey
        .as_deref()
        .and_then(|json| serde_json::from_str(json).ok());
    let budget = settings.daily_budget();
    let mut copy = copy_status(state.phase, &progress, facts.as_ref(), budget);
    if let Run::Limited { resumes_at, .. } = run
        && let Some(left) = copy.seconds_left.as_mut()
    {
        // The estimate starts from a fresh window; this one opens later.
        *left += resumes_at.saturating_sub(now).max(0) as u64;
        copy.days_left = Some(days(*left));
    }
    let mut warnings: Vec<String> = match state.warnings.as_deref() {
        Some(json) => serde_json::from_str(json).unwrap_or_default(),
        None => facts
            .as_ref()
            .map(|f| f.warnings.clone())
            .unwrap_or_default(),
    };
    if let Some(quota) = facts.as_ref().and_then(|f| f.quota)
        && quota.limit > 0
        && quota.used.saturating_mul(10) > quota.limit.saturating_mul(9)
    {
        warnings.push("quota".to_owned());
    }
    if let Some(trouble) = running.trouble {
        warnings.push(trouble.as_str().to_owned());
    }
    // Before the runner looked, the store says enough.
    let run = match (run, state.phase) {
        (Run::Starting, CopyPhase::NotStarted) => &Run::WaitingToStart,
        (Run::Starting, CopyPhase::Done) => &Run::UpToDate,
        (Run::Starting, _) => &Run::Connecting(None),
        (run, _) => run,
    };
    let (sync_state, words) = words(run, &copy, &warnings, running.trouble, settings);
    let status = SyncStatus {
        state: sync_state,
        reason: reason(run),
        since: rfc3339(running.since),
        checked_at: wire.counts().last_received.and_then(rfc3339),
        words,
        budget: BudgetStatus {
            used: spent,
            of: budget,
            resumes_at: match run {
                Run::Limited { resumes_at, .. } => rfc3339(*resumes_at),
                _ => None,
            },
        },
        copy,
        warnings,
    };
    Some((status, took))
}

/// What an account's submission server lacks, in words naming the
/// account and the server (the CLI's, and the window's banner).
pub(crate) fn send_trouble(lang: Lang, trouble: SendTrouble, name: &str, host: &str) -> String {
    use owl_words::state::banner as said;
    let args = said::SmtpNoTls { name, host };
    match trouble {
        SendTrouble::NoTls => said::smtp_no_tls(lang, args),
        SendTrouble::NoPlain => said::smtp_no_plain(
            lang,
            said::SmtpNoPlain {
                name: args.name,
                host: args.host,
            },
        ),
        SendTrouble::Certificate => said::smtp_certificate(
            lang,
            said::SmtpCertificate {
                name: args.name,
                host: args.host,
            },
        ),
    }
}

/// UTC seconds as the link writes instants.
fn rfc3339(at: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(at, 0)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

/// Which of copy.md section 5's cases the runner is in: its words say it,
/// but for our own budget, which has no words of the server's.
fn reason(run: &Run) -> Option<Reason> {
    match run {
        Run::Limited { words: None, .. } => Some(Reason::Budget),
        Run::Limited {
            words: Some(words), ..
        }
        | Run::Connecting(Some(words))
        | Run::Offline(words)
        | Run::NeedsSignIn(words)
        | Run::Unavailable(words)
        | Run::Error(words) => words.reason(),
        Run::Starting
        | Run::WaitingToStart
        | Run::Connecting(None)
        | Run::Copying
        | Run::Paused
        | Run::UpToDate
        | Run::DiskFull(_) => None,
    }
}

/// How far the copy is: the store's counts, and the survey's while the
/// headers are still coming.
fn copy_status(
    phase: CopyPhase,
    progress: &CopyProgress,
    facts: Option<&CopyFacts>,
    budget: u64,
) -> CopyStatus {
    let phase = match phase {
        CopyPhase::NotStarted => Phase::NotStarted,
        CopyPhase::Headers => Phase::Headers,
        CopyPhase::Recent => Phase::Recent,
        CopyPhase::Rest => Phase::Rest,
        CopyPhase::Done => Phase::Done,
    };
    let listing = matches!(phase, Phase::NotStarted | Phase::Headers);
    // While the headers come, the survey knows more than the store.
    let survey = |of_store: u64, of_survey: Option<u64>| {
        if listing {
            of_store.max(of_survey.unwrap_or(0))
        } else {
            of_store
        }
    };
    let headers = survey(progress.listed, facts.map(|f| f.messages + f.junk_messages));
    let recent = survey(
        progress.recent_full + progress.recent_waiting,
        facts.map(|f| f.recent_messages),
    );
    let rest = survey(
        progress.rest_full + progress.rest_waiting,
        facts.map(|f| f.messages.saturating_sub(f.recent_messages)),
    );
    let bytes = survey(
        progress.full_bytes + progress.waiting_bytes,
        facts.map(|f| f.bytes),
    );
    let left = bytes.saturating_sub(progress.full_bytes);
    let seconds_left =
        (phase != Phase::Done && left > 0).then(|| survey::estimate(left, budget).as_secs());
    CopyStatus {
        phase,
        headers: [progress.listed, headers],
        recent: [progress.recent_full, recent],
        rest: [progress.rest_full, rest],
        bytes: [progress.full_bytes, bytes],
        days_left: seconds_left.map(days),
        seconds_left,
    }
}

/// The background process's language: the CLI's and the MCP server's.
const LANG: Lang = Lang::English;

/// The copy's step, as `status.copying` names it, and its counts.
fn phase_words(copy: &CopyStatus) -> (&'static str, [u64; 2]) {
    match copy.phase {
        Phase::Headers | Phase::NotStarted => (status::phase::HEADERS.get(LANG), copy.headers),
        Phase::Recent => (status::phase::RECENT.get(LANG), copy.recent),
        Phase::Rest | Phase::Done => (status::phase::REST.get(LANG), copy.rest),
    }
}

/// The state, and its plain words.
fn words(
    run: &Run,
    copy: &CopyStatus,
    warnings: &[String],
    trouble: Option<SendTrouble>,
    settings: &Account,
) -> (SyncState, String) {
    let name = settings.name.as_str();
    let copy_warnings = warnings
        .iter()
        .any(|w| w != "quota" && SendTrouble::parse(w).is_none());
    match run {
        Run::Starting | Run::Connecting(None) => {
            (SyncState::Connecting, status::connecting(LANG, name))
        }
        Run::Connecting(Some(words)) => (SyncState::Connecting, words.to_string()),
        Run::WaitingToStart => (
            SyncState::WaitingToStart,
            status::waiting_to_start(LANG, name),
        ),
        Run::Copying => {
            let (what, [done, of]) = phase_words(copy);
            (
                SyncState::Copying,
                status::copying(
                    LANG,
                    status::Copying {
                        done: grouped(LANG, done),
                        of: grouped(LANG, of),
                        what,
                    },
                ),
            )
        }
        Run::Paused => (SyncState::Paused, status::paused(LANG, name)),
        Run::Limited {
            words: Some(words), ..
        } => (SyncState::Limited, words.to_string()),
        Run::Limited {
            resumes_at,
            words: None,
        } => {
            let at = chrono::DateTime::from_timestamp(*resumes_at, 0)
                .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
                .unwrap_or_default();
            (
                SyncState::Limited,
                status::budget_spent(
                    LANG,
                    status::BudgetSpent {
                        at,
                        budget: size(LANG, settings.daily_budget()),
                        name,
                    },
                ),
            )
        }
        Run::UpToDate if copy_warnings => (SyncState::UpToDate, status::maybe_hidden(LANG, name)),
        Run::UpToDate if let Some(trouble) = trouble => {
            let host = settings.smtp_server().map_or("", |(host, _)| host);
            (SyncState::UpToDate, send_trouble(LANG, trouble, name, host))
        }
        Run::UpToDate => (SyncState::UpToDate, status::up_to_date(LANG, name)),
        Run::Offline(words) => (SyncState::Offline, words.to_string()),
        Run::NeedsSignIn(words) => (SyncState::NeedsSignIn, words.to_string()),
        Run::Unavailable(words) => (SyncState::Unavailable, words.to_string()),
        Run::DiskFull(pause) => (
            SyncState::DiskFull,
            crate::daemon::paused_words(*pause).to_owned(),
        ),
        Run::Error(words) => (SyncState::Error, words.to_string()),
    }
}
