use owl_bench::Sandbox;
use owl_config::{Account, Config, ConfigFile};
use owl_types::AccountId;

const DEFAULTS: &str = include_str!("../defaults.toml");

fn travail() -> AccountId {
    AccountId::try_from("travail".to_owned()).unwrap()
}

/// `defaults.toml` lists every setting and its default once; the code
/// must agree with it, key for key.
#[test]
fn the_codes_defaults_are_defaults_toml() {
    let mut listed: toml::Table = DEFAULTS.parse().unwrap();
    let listed_account = listed
        .remove("account")
        .expect("defaults.toml has [account]");

    // The file the code writes with nothing set.
    let sandbox = Sandbox::new();
    let path = sandbox.root().join("config/hocus-owl/config.toml");
    let (mut file, problem) = ConfigFile::open(&path);
    assert!(problem.is_none());
    file.save(Config::default()).unwrap();
    let written: toml::Table = std::fs::read_to_string(&path).unwrap().parse().unwrap();
    assert_eq!(written, listed);

    // A new account's settings, but for what each account says itself.
    let mut account =
        toml::Table::try_from(Account::new(travail(), "Travail", "ada@example.com")).unwrap();
    for own in ["id", "name", "address"] {
        account.remove(own).unwrap();
    }
    assert_eq!(toml::Value::Table(account), listed_account);
}

/// An account that says only what it must reads with the same defaults.
#[test]
fn a_bare_account_reads_with_the_defaults() {
    let sandbox = Sandbox::new();
    let path = sandbox.root().join("config.toml");
    std::fs::write(
        &path,
        "version = 1\n[[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"ada@example.com\"\n",
    )
    .unwrap();
    let (file, problem) = ConfigFile::open(&path);
    assert!(problem.is_none(), "{problem:?}");
    assert_eq!(
        file.config().accounts,
        [Account::new(travail(), "Travail", "ada@example.com")]
    );
    assert!(file.config().agents.on);
}
