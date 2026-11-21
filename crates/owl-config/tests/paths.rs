use owl_bench::Sandbox;
use owl_config::{Paths, PathsError};
use owl_types::AccountId;

#[test]
fn paths_are_the_sandboxs() {
    let sandbox = Sandbox::new();
    let paths = Paths::from_lookup(|name| sandbox.var(name)).unwrap();
    let travail = AccountId::try_from("travail".to_owned()).unwrap();
    for path in [
        paths.config_file(),
        paths.store_dir(&travail),
        paths.lock_file(),
        paths.socket(),
    ] {
        assert!(
            path.starts_with(sandbox.root()),
            "{} is outside the sandbox",
            path.display()
        );
    }
    assert!(
        paths
            .config_file()
            .ends_with("config/hocus-owl/config.toml")
    );
    assert!(
        paths
            .store_dir(&travail)
            .ends_with("data/hocus-owl/travail")
    );
    assert!(paths.socket().ends_with("run/hocus-owl/daemon.sock"));
}

#[test]
fn no_runtime_dir_is_refused() {
    let sandbox = Sandbox::new();
    let without = |name: &str| {
        (name != "XDG_RUNTIME_DIR")
            .then(|| sandbox.var(name))
            .flatten()
    };
    assert_eq!(Paths::from_lookup(without), Err(PathsError::NoRuntimeDir));
    // A relative one counts as none: never a socket in the current folder.
    let relative = |name: &str| match name {
        "XDG_RUNTIME_DIR" => Some("run".into()),
        _ => sandbox.var(name),
    };
    assert_eq!(Paths::from_lookup(relative), Err(PathsError::NoRuntimeDir));
    assert!(
        PathsError::NoRuntimeDir
            .to_string()
            .contains("never falls back to /tmp")
    );
}
