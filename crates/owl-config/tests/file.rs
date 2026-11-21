use std::os::unix::fs::PermissionsExt;

use owl_bench::Sandbox;
use owl_config::{ConfigError, ConfigFile, Presence, SignInMethod};
use owl_types::{AgentsDo, AgentsRead};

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
