//! 50,000 invented conversations, French and English, shaped like the
//! mockup's rows (mockups/index.html): sender, count, subject — snippet,
//! time, unread, important, and now and then a fold of automated mail.

pub struct Conv {
    pub sender: String,
    pub initials: String,
    pub color: (u8, u8, u8),
    pub count: u32,
    pub subject: String,
    pub snippet: String,
    pub time: String,
    pub unread: bool,
    pub important: bool,
    /// A fold of automated mail: how many it holds.
    pub fold: Option<u32>,
}

const FIRST: &[&str] = &[
    "Gérard", "Hélène", "Sophie", "Malik", "Claire", "Inès", "Thomas", "Nadia", "Paul", "Jérôme",
    "Emma", "Oliver", "Grace", "Lucas", "Amélie", "Noah", "Chloé", "Hugo", "Ava", "Léa",
];
const LAST: &[&str] = &[
    "Lenoir", "Vauquois", "Garnier", "Benali", "Dumas", "Caron", "Vidal", "Ferrand", "Ritter",
    "Moreau", "Walker", "Bennett", "Fournier", "Hughes", "Lambert", "Clarke", "Roux", "Price",
];
const SUBJECTS: &[&str] = &[
    "Re: Devis pour la refonte du portail client",
    "Planning de décembre : tes dispos ?",
    "Point jeudi : ordre du jour",
    "Vous souvenez-vous de nous ?",
    "Invitation : revue de sprint, jeu. 3 déc. 14:00",
    "Accès à la recette, identifiants",
    "Quarterly report: numbers and next steps",
    "Re: Lunch on Friday?",
    "Facture de novembre disponible",
    "Your order has shipped",
    "Re: Re: Fenêtre de maintenance de mardi",
    "Draft agenda for the offsite",
    "Noël chez nous ?",
    "Proposition : import de nuit des caisses",
];
const SNIPPETS: &[&str] = &[
    "Merci pour la v2, elle nous convient sur le fond. Deux questions avant de signer…",
    "Peux-tu me dire avant lundi quels jours tu poses, et si tu peux couvrir l'astreinte ?",
    "Pour jeudi : 1. le point sur Verrières, 2. les congés, 3. la démo de l'export.",
    "Cela fait longtemps ! Vous aviez réalisé en 2017 l'application de gestion des stocks…",
    "Thanks for the draft. A few comments inline, mostly about the timeline and the budget.",
    "Sounds good to me — shall we say 12:30 at the usual place?",
    "Montant : 148,20 € TTC. Prélèvement le 5 décembre.",
    "Your parcel is on its way and should arrive between Tuesday and Thursday.",
];
const FOLDS: &[&str] = &[
    "Activité des dépôts, GitHub",
    "Pipelines réussis, GitLab",
    "Commentaires sur ce que tu suis",
];
const COLORS: &[(u8, u8, u8)] = &[
    (0x8F, 0xB3, 0xFF),
    (0xE0, 0x7A, 0xB5),
    (0x3F, 0xB8, 0xAF),
    (0x9B, 0x84, 0xF0),
    (0xF5, 0xB4, 0x4A),
    (0x7B, 0xC6, 0x7E),
];

/// A small deterministic generator: the same list every run.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
    fn pick<'a>(&mut self, v: &'a [&'a str]) -> &'a str {
        v[self.next() % v.len()]
    }
}

pub fn generate(n: usize) -> Vec<Conv> {
    let mut r = Lcg(48_213);
    (0..n)
        .map(|i| {
            if i % 97 == 3 {
                let name = r.pick(FOLDS);
                return Conv {
                    sender: name.to_owned(),
                    initials: "GH".into(),
                    color: (0x55, 0x5E, 0x75),
                    count: 5 + (r.next() % 40) as u32,
                    subject: "11 fusionnées, 6 commits poussés, 3 ouvertes".into(),
                    snippet: String::new(),
                    time: String::new(),
                    unread: false,
                    important: false,
                    fold: Some(5 + (r.next() % 40) as u32),
                };
            }
            let first = r.pick(FIRST);
            let last = r.pick(LAST);
            let minutes = i * 7;
            let time = if minutes < 24 * 60 {
                format!("{}:{:02}", (8 - (minutes / 60) as i64).rem_euclid(24), 59 - minutes % 60)
            } else {
                format!("{} nov.", 21 - (minutes / (24 * 60)) as i64 % 21)
            };
            Conv {
                sender: format!("{first} {last}"),
                initials: format!("{}{}", &first[..1], &last[..1]),
                color: COLORS[r.next() % COLORS.len()],
                count: 1 + (r.next() % 5) as u32,
                subject: r.pick(SUBJECTS).to_owned(),
                snippet: r.pick(SNIPPETS).to_owned(),
                time,
                unread: i % 3 == 0,
                important: i % 13 == 0,
                fold: None,
            }
        })
        .collect()
}
