use std::os::unix::fs::PermissionsExt;

use owl_bench::Sandbox;
use owl_config::{Account, Appearance, ConfigError, ConfigFile, Presence, SignInMethod};
use owl_types::{AccountId, AgentsDo, AgentsRead};

/// The example of foundations.md, section 7.
const EXAMPLE: &str = r##"version = 1

[agents]
on = true                  # "Les agents (MCP)": off stops every agent at once

[[account]]
id = "travail"             # permanent: the store's folder
name = "Travail"
address = "ada@example.com"
colour = "#3b6ea8"
presence = "notify"        # notify | window | on-demand (S3, S32)
provider = "gmail"         # gmail | imap
sign-in = "goa"            # goa | app-password
goa-account = "account_1700000000_0"
agents-read = "nothing"    # all | all-but-set-apart | nothing
agents-do = "read"         # read | drafts | tidy
"##;

#[test]
fn the_specs_example_round_trips() {
    let sandbox = Sandbox::new();
    let path = sandbox.root().join("config/hocus-owl/config.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, EXAMPLE).unwrap();
    let (mut file, problem) = ConfigFile::open(&path);
    assert!(problem.is_none(), "{problem:?}");
    let read = file.config().clone();
    let account = &read.accounts[0];
    assert_eq!(account.id.as_str(), "travail");
    assert_eq!(account.presence, Presence::Notify);
    assert_eq!(account.sign_in, SignInMethod::Goa);
    assert_eq!(account.goa_account.as_deref(), Some("account_1700000000_0"));
    assert_eq!(account.agents_read, AgentsRead::Nothing);
    assert_eq!(account.agents_do, AgentsDo::Read);

    // Written and read back: the same configuration, a private file.
    let mut changed = read.clone();
    changed.accounts[0].agents_do = AgentsDo::Tidy;
    file.save(changed.clone()).unwrap();
    let (again, problem) = ConfigFile::open(&path);
    assert!(problem.is_none(), "{problem:?}");
    assert_eq!(again.config(), &changed);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    // Nothing left beside it.
    assert_eq!(
        std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
        1
    );
}

#[test]
fn an_invalid_file_is_named_by_line_and_kept() {
    let sandbox = Sandbox::new();
    let path = sandbox.root().join("config.toml");
    std::fs::write(&path, EXAMPLE).unwrap();
    let (mut file, _) = ConfigFile::open(&path);
    let good = file.config().clone();

    // Line 11: a presence that does not exist.
    let broken = EXAMPLE.replace("presence = \"notify\"", "presence = \"sometimes\"");
    std::fs::write(&path, &broken).unwrap();
    let problem = file.reload().unwrap_err();
    let ConfigError::Invalid { line, words, .. } = &problem else {
        panic!("{problem}")
    };
    assert_eq!(*line, Some(11), "{problem}");
    assert!(words.contains("sometimes"), "{problem}");
    assert!(problem.to_string().contains("line 11"), "{problem}");
    // The last good configuration stays, and the file is never overwritten.
    assert_eq!(file.config(), &good);
    assert!(matches!(
        file.save(good.clone()),
        Err(ConfigError::Invalid { .. })
    ));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);

    // At start, the same words, and the file left as it is.
    let (opened, problem) = ConfigFile::open(&path);
    assert!(matches!(
        problem,
        Some(ConfigError::Invalid { line: Some(11), .. })
    ));
    assert!(opened.config().accounts.is_empty());
}

#[test]
fn a_duplicate_id_and_another_version_are_named_by_line() {
    let sandbox = Sandbox::new();
    let path = sandbox.root().join("config.toml");
    let twice = format!(
        "{EXAMPLE}\n[[account]]\nid = \"travail\"\nname = \"Encore\"\naddress = \"ada@example.org\"\n"
    );
    std::fs::write(&path, twice).unwrap();
    let (_, problem) = ConfigFile::open(&path);
    let problem = problem.unwrap();
    assert!(
        problem
            .to_string()
            .contains("line 18: two accounts have the id `travail`"),
        "{problem}"
    );

    std::fs::write(&path, EXAMPLE.replace("version = 1", "version = 2")).unwrap();
    let (_, problem) = ConfigFile::open(&path);
    assert!(problem.unwrap().to_string().contains("line 1: version 2"));
}

/// A person edits the file while the background process runs, then the
/// process changes a setting from what it read before: the change is made
/// in the file as it is now, so their edits (a setting, an account,
/// comments, order) stay, and so do the spec's comments.
/// "Apparence" (#247): a file that does not say it follows the desktop;
/// the choice is one value under `[window]`, written where a person's
/// file had none and changed in place after that, the rest as it was.
#[test]
fn the_window_s_appearance_is_one_value() {
    let sandbox = Sandbox::new();
    let path = sandbox.root().join("config.toml");
    std::fs::write(&path, EXAMPLE).unwrap();
    let (mut file, problem) = ConfigFile::open(&path);
    assert!(problem.is_none(), "{problem:?}");
    let read = file.config().clone();
    assert_eq!(read.window.appearance, Appearance::Desktop);

    let mut dark = read.clone();
    dark.window.appearance = Appearance::Dark;
    let written = file.change(&read, dark.clone()).unwrap();
    assert_eq!(written, dark);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with(EXAMPLE.trim_end()), "{text}");
    assert!(text.contains("[window]\nappearance = \"dark\""), "{text}");
    // Read again, as at the next start.
    let (again, problem) = ConfigFile::open(&path);
    assert!(problem.is_none(), "{problem:?}");
    assert_eq!(again.config().window.appearance, Appearance::Dark);

    for (appearance, said) in [
        (Appearance::Light, "light"),
        (Appearance::Desktop, "desktop"),
    ] {
        let base = file.current().unwrap();
        let mut next = base.clone();
        next.window.appearance = appearance;
        file.change(&base, next).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(&format!("[window]\nappearance = \"{said}\"")),
            "{text}"
        );
        assert_eq!(text.matches("appearance").count(), 1, "{text}");
    }

    // A value that is none of the three: the file is refused by its line.
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("\"desktop\"", "\"sepia\"")).unwrap();
    let Err(ConfigError::Invalid { line, .. }) = file.reload() else {
        panic!("sepia taken");
    };
    assert!(line.is_some());
    assert_eq!(file.config().window.appearance, Appearance::Desktop);
}

#[test]
fn a_change_keeps_what_a_person_wrote_since() {
    let sandbox = Sandbox::new();
    let path = sandbox.root().join("config.toml");
    std::fs::write(&path, EXAMPLE).unwrap();
    let (mut file, _) = ConfigFile::open(&path);
    let read = file.config().clone();

    // By hand, and no SIGHUP: a name, a comment, an account.
    let edited = EXAMPLE.replace("name = \"Travail\"", "name = \"Boulot\"       # mine")
        + "\n# Home, added by hand.\n[[account]]\nid = \"perso\"\nname = \"Perso\"\n\
           address = \"ines@example.org\"\n";
    std::fs::write(&path, &edited).unwrap();

    let mut changed = read.clone();
    changed.accounts[0].agents_do = AgentsDo::Tidy;
    let written = file.change(&read, changed).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        edited.replace("agents-do = \"read\"", "agents-do = \"tidy\""),
        "the one change, and nothing else"
    );
    let names: Vec<&str> = written.accounts.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Boulot", "Perso"]);
    assert_eq!(written.accounts[0].agents_do, AgentsDo::Tidy);
    assert_eq!(file.config(), &written);

    // An account removed and its comment with it, one added after the
    // others, a setting gone; the rest as the person left it.
    let base = file.current().unwrap();
    let mut next = base.clone();
    next.accounts.retain(|a| a.id.as_str() != "perso");
    next.accounts[0].goa_account = None;
    let atelier = AccountId::try_from("atelier".to_owned()).unwrap();
    next.accounts
        .push(Account::new(atelier, "Atelier", "carla@atelier.example"));
    file.change(&base, next.clone()).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    for kept in [
        "on = true                  # \"Les agents (MCP)\": off stops every agent at once",
        "name = \"Boulot\"       # mine",
        "agents-do = \"tidy\"         # read | drafts | tidy",
    ] {
        assert!(text.contains(kept), "{kept}:\n{text}");
    }
    for gone in ["perso", "Home, added by hand", "goa-account"] {
        assert!(!text.contains(gone), "{gone}:\n{text}");
    }
    assert!(
        text.find("id = \"travail\"") < text.find("id = \"atelier\""),
        "{text}"
    );
    let (again, problem) = ConfigFile::open(&path);
    assert!(problem.is_none(), "{problem:?}");
    assert_eq!(again.config(), &next);
}
