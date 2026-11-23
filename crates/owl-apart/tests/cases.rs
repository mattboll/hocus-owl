//! Ticket 3's cases beyond the fixtures: where a secret hides, folding,
//! and the bits the store keeps.

use owl_apart::{Message, Reason, Reasons, Rules, Verdict};

fn rules() -> Rules {
    Rules::builtin().unwrap()
}

#[test]
fn a_password_only_in_the_hidden_text_sets_apart() {
    let message = Message {
        subject: "Lunch",
        visible_text: "Lunch at noon?",
        hidden_text: "Mot de passe : Tq7#vR2m",
        ..Message::default()
    };
    let verdict = rules().check(&message);
    assert!(verdict.reasons.contains(Reason::Secret));
    assert_eq!(verdict.rules, ["secret-keyword"]);
    let shown_only = Message {
        hidden_text: "",
        ..message
    };
    assert_eq!(rules().check(&shown_only), Verdict::default());
}

#[test]
fn a_password_only_in_an_attachment_s_text_sets_apart() {
    let message = Message {
        subject: "VPN",
        visible_text: "Ci-joint la procédure.",
        attachment_names: &["procedure.pdf"],
        ..Message::default()
    };
    let rules = rules();
    assert_eq!(rules.check(&message), Verdict::default());
    let text = rules.check_attachment_text("Identifiants VPN\nmot de passe = Vpn!2026x");
    assert_eq!(text.rules, ["secret-keyword"]);
    let whole = rules.check(&message).merge(text);
    assert!(whole.reasons.contains(Reason::Secret));
}

#[test]
fn case_accents_and_spaces_fold_first() {
    let rules = rules();
    for text in [
        "MOT  DE   PASSE : x7#Rq9",
        "Mot de passe :\u{a0}x7#Rq9",
        "CODE DE VE\u{301}RIFICATION : 482913",
        "code de verification : 482913",
    ] {
        let verdict = rules.check(&Message {
            visible_text: text,
            ..Message::default()
        });
        assert_eq!(verdict.rules, ["secret-keyword"], "{text:?}");
    }
    let verdict = rules.check(&Message {
        subject: "Strictement Confidentiel",
        ..Message::default()
    });
    assert_eq!(verdict.rules, ["confidential-marker"]);
}

#[test]
fn reasons_add_up_and_keep_the_store_s_bits() {
    let verdict = rules().check(&Message {
        subject: "Confidentiel",
        visible_text: "Mot de passe : Tq7#vR2m",
        content_types: &["multipart/encrypted"],
        ..Message::default()
    });
    assert_eq!(
        verdict.rules,
        ["secret-keyword", "confidential-marker", "unsure-encrypted"]
    );
    // Stored in `messages.apart`: these bits never change meaning.
    assert_eq!(verdict.reasons.bits(), 0b111);
    let secret = Reasons::from_bits(1);
    assert!(secret.contains(Reason::Secret) && !secret.contains(Reason::Unsure));
    assert!(Reasons::from_bits(2).contains(Reason::Confidential));
    assert!(Reasons::from_bits(4).contains(Reason::Unsure));
    // The store counts unsure whatever the toggles say, by this bit.
    assert!(Reasons::from_bits(owl_types::apart::UNSURE).contains(Reason::Unsure));
    assert!(Reasons::default().is_empty());
}

#[test]
fn every_rule_gives_its_reason() {
    for (id, reason) in rules().ids() {
        let expected = match id.split('-').next() {
            Some("secret") => Reason::Secret,
            Some("confidential") => Reason::Confidential,
            Some("unsure") => Reason::Unsure,
            _ => panic!("{id}: a rule's id starts with its reason"),
        };
        assert_eq!(reason, expected, "{id}");
    }
}
