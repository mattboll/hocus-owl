use owl_types::{AccountId, same_identity, slug};

#[test]
fn names_slug_to_readable_ids() {
    assert_eq!(slug("Travail"), "travail");
    assert_eq!(slug("  Été — perso  "), "ete-perso");
    assert_eq!(slug("Œuvres & Cœur"), "oeuvres-coeur");
    assert_eq!(slug("Straße 2"), "strasse-2");
    // Nothing readable left: still a usable id.
    assert_eq!(slug("仕事"), "account");
    assert_eq!(slug(""), "account");
}

#[test]
fn a_taken_id_gets_a_number() {
    let taken = ["travail", "travail-2"].map(|s| AccountId::try_from(s.to_owned()).unwrap());
    let is_taken = |id: &AccountId| taken.contains(id);
    assert_eq!(
        AccountId::from_name("Travail", is_taken).as_str(),
        "travail-3"
    );
    assert_eq!(AccountId::from_name("Perso", is_taken).as_str(), "perso");
    assert_eq!(
        AccountId::from_name("Travail", |id: &AccountId| id.as_str() == "travail").as_str(),
        "travail-2"
    );
}

#[test]
fn only_safe_folder_names_are_ids() {
    for bad in ["", "Travail", "../x", "a/b", "-a", "a-", "a--b", "é"] {
        assert!(
            AccountId::try_from(bad.to_owned()).is_err(),
            "{bad:?} accepted"
        );
    }
    assert!(AccountId::try_from("travail-2".to_owned()).is_ok());
}

#[test]
fn gmail_identities_compare_without_dots() {
    assert!(same_identity("_A.D.A@Gmail.com", "_ada@gmail.com"));
    assert!(same_identity(
        "_a.d.a@googlemail.com",
        "_ada@googlemail.com"
    ));
    // Elsewhere, a dot is a different mailbox; case never matters.
    assert!(!same_identity("a.d.a@example.com", "ada@example.com"));
    assert!(same_identity("Ada@Example.com", "ada@example.com"));
    // Only the local part loses its dots.
    assert!(!same_identity("_ada@gmail.com", "_ada@gmailcom"));
}
