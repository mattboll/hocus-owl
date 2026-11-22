//! Spike 9's synthetic corpus (`spikes/store/src/corpus.rs`), ported as
//! it is for `search::budget`: message `i` is the same every time, so the
//! numbers compare with the spike's. French and English, Zipf-distributed
//! words, 5,000 senders, dates over 2011–2026, one message in five with an
//! attachment's text. Invented text only.

/// SplitMix64: small, fast, good enough for a corpus.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03)
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn f64(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// A log-normal draw (Box–Muller).
    pub fn lognormal(&mut self, median: f64, sigma: f64) -> f64 {
        let u1 = self.f64().max(1e-12);
        let u2 = self.f64();
        let z = (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos();
        median * (sigma * z).exp()
    }
}

const FR: &str = "de la le et les des à en un une du que qui pour dans est pas sur au par plus ne il nous vous ce avec se son mais on comme tout fait été elle ou bien sans peut cette même aussi très ces leur deux sont avoir faire dit tous après encore donc alors entre moins chez fois toujours depuis avant semaine lundi mardi mercredi jeudi vendredi merci bonjour cordialement projet devis facture réunion maquette livraison client équipe planning rapport version mise ligne date délai demande réponse proposition contrat maintenance serveur déploiement recette accès compte document pièce jointe dossier rendez-vous congés astreinte sprint revue démo export données sécurité mot passe validation signature budget commande paiement montant prélèvement échéance réservation billet concert hôtel école enfants vacances été hiver noël anniversaire œuvre cœur où déjà problème question idée retour suite point ordre jour salle visio équipe nouvelle prochaine dernière première année mois heure minute matin soir besoin temps travail";
const EN: &str = "the of and to a in is it you that he was for on are with as I his they be at one have this from or had by not word but what some we can out other were all there when up use your how said an each she which do their time if will way about many then them write would like so these her long make thing see him two has look more day could go come did number sound no most people my over know water than call first who may down side been now find any new work part take get place made live where after back little only round man year came show every good me give our under name very through just form sentence great think say help low line differ turn cause much mean before move right boy old too same tell does set three want air well also play small end put home read hand port large spell add even land here must big high such follow act why ask men change went light kind off need house picture try us again animal point mother world near build self earth father invoice meeting draft review release deploy pipeline merge request build failed passed agenda offsite parcel delivery order payment account password security update newsletter subscription weekly report schedule";

const FIRST: &[&str] = &[
    "Gérard", "Claire", "Malik", "Sophie", "Hélène", "Thomas", "Nadia", "Inès", "Paul", "Jérôme",
    "Léa", "Hugo", "Emma", "Louis", "Chloé", "Lucas", "Manon", "Jules", "Camille", "Arthur", "Zoé",
    "Raphaël", "Alice", "Gabriel", "Juliette", "Adam", "Anaïs", "Noé", "Élise", "Théo", "Grace",
    "Oliver", "Amelia", "Jack", "Olivia", "Harry", "Isla", "George", "Ava", "Noah", "Mia", "Leo",
    "Ivy", "Oscar", "Freya", "Henry", "Lily", "Charlie", "Rosie", "Alfie", "Ninon", "Bastien",
    "Céline", "Yanis", "Maëlle", "Kévin", "Sarah", "Mehdi", "Lison", "Pierre",
];
const LAST: &[&str] = &[
    "Lenoir",
    "Dumas",
    "Benali",
    "Garnier",
    "Vauquois",
    "Vidal",
    "Ferrand",
    "Caron",
    "Ritter",
    "Roux",
    "Moreau",
    "Fournier",
    "Lambert",
    "Martin",
    "Bernard",
    "Dubois",
    "Thomas",
    "Robert",
    "Richard",
    "Petit",
    "Durand",
    "Leroy",
    "Simon",
    "Laurent",
    "Lefèvre",
    "Michel",
    "Garcia",
    "David",
    "Bertrand",
    "Morel",
    "Girard",
    "André",
    "Mercier",
    "Dupont",
    "Blanc",
    "Guérin",
    "Muller",
    "Henry",
    "Roussel",
    "Nicolas",
    "Perrin",
    "Morin",
    "Mathieu",
    "Clément",
    "Gauthier",
    "Dumont",
    "Lopez",
    "Fontaine",
    "Chevalier",
    "Robin",
    "Smith",
    "Jones",
    "Taylor",
    "Brown",
    "Williams",
    "Wilson",
    "Johnson",
    "Davies",
    "Clarke",
    "Evans",
    "Hughes",
    "Edwards",
    "Wright",
    "Walker",
    "Green",
    "Hall",
    "Wood",
    "Harris",
    "Lewis",
    "Martinez",
    "Roy",
    "Kowalski",
    "Nowak",
    "Rossi",
    "Bianchi",
    "Schmidt",
    "Weber",
    "Becker",
    "Hoffmann",
    "Wagner",
];

const SYL: &[&str] = &[
    "ka", "lo", "mi", "ra", "te", "su", "no", "vi", "dé", "pa", "ri", "zo", "be", "ga", "fu", "lé",
    "mo", "ni", "sa", "tu", "ve", "xo", "ja", "ké", "do", "pè", "ru", "ci", "wa", "yo", "bri",
    "tra", "plo", "gre", "sto", "fla", "cri", "dro", "ain", "eur", "ion", "ent", "ou", "ai", "an",
    "or",
];

pub struct Corpus {
    fr: Vec<String>,
    en: Vec<String>,
    cdf: Vec<f64>,
    people: Vec<(String, String)>,
    lenoir: usize,
}

/// 2011-01-01 and 2026-11-21, UTC seconds.
pub const START: i64 = 1_293_840_000;
pub const END: i64 = 1_795_219_200;

pub struct Msg {
    pub id: u64,
    pub date: i64,
    pub from_name: String,
    pub from_addr: String,
    pub to: String,
    pub subject: String,
    pub body: String,
    pub att_names: String,
    pub att_text: String,
    pub unread: bool,
}

impl Corpus {
    pub fn new() -> Self {
        let mut r = Rng::new(42);
        let synth: Vec<String> = (0..120_000)
            .map(|_| {
                let n = 2 + r.below(3) as usize;
                (0..n)
                    .map(|_| SYL[r.below(SYL.len() as u64) as usize])
                    .collect()
            })
            .collect();
        let mut fr: Vec<String> = FR.split(' ').map(str::to_owned).collect();
        let mut en: Vec<String> = EN.split(' ').map(str::to_owned).collect();
        fr.extend(synth.iter().cloned());
        en.extend(synth);
        // Zipf–Mandelbrot over ranks: a few words very common, a long tail.
        let n = fr.len().max(en.len());
        let mut cdf = Vec::with_capacity(n);
        let mut acc = 0.0;
        for k in 0..n {
            acc += 1.0 / (k as f64 + 2.7).powf(1.07);
            cdf.push(acc);
        }
        for c in &mut cdf {
            *c /= acc;
        }
        let mut people = Vec::new();
        let mut lenoir = 0;
        for i in 0..5_000u64 {
            let mut r = Rng::new(1_000_000 + i);
            let f = FIRST[r.below(FIRST.len() as u64) as usize];
            let l = LAST[r.below(LAST.len() as u64) as usize];
            let dom = format!(
                "{}.example",
                SYL[r.below(SYL.len() as u64) as usize].to_owned()
                    + SYL[r.below(SYL.len() as u64) as usize]
                    + "-"
                    + &l.to_lowercase()
            );
            if f == "Gérard" && l == "Lenoir" && lenoir == 0 {
                lenoir = people.len();
            }
            people.push((
                format!("{f} {l}"),
                format!("{}.{}@{dom}", f.to_lowercase(), l.to_lowercase()),
            ));
        }
        if lenoir == 0 {
            lenoir = people.len();
            people.push((
                "Gérard Lenoir".into(),
                "gerard.lenoir@verrieres-lenoir.example".into(),
            ));
        }
        Corpus {
            fr,
            en,
            cdf,
            people,
            lenoir,
        }
    }

    /// The French vocabulary's word at rank `k` (0 is the most common).
    pub fn fr_word(&self, k: usize) -> &str {
        &self.fr[k]
    }

    fn word<'a>(&'a self, r: &mut Rng, vocab: &'a [String]) -> &'a str {
        let u = r.f64();
        let k = self.cdf.partition_point(|&c| c < u).min(vocab.len() - 1);
        &vocab[k]
    }

    fn sentences(&self, r: &mut Rng, vocab: &[String], words: usize, out: &mut String) {
        let mut left = words;
        while left > 0 {
            let n = (6 + r.below(13) as usize).min(left);
            for i in 0..n {
                let w = self.word(r, vocab);
                if i == 0 {
                    let mut c = w.chars();
                    if let Some(f) = c.next() {
                        out.extend(f.to_uppercase());
                        out.push_str(c.as_str());
                    }
                } else {
                    out.push(' ');
                    out.push_str(w);
                }
            }
            out.push_str(if r.below(8) == 0 { " ?\n" } else { ". " });
            left -= n;
        }
    }

    /// Message `id`, the same every time.
    pub fn msg(&self, id: u64) -> Msg {
        let mut r = Rng::new(id);
        let french = r.below(10) < 6;
        let vocab = if french { &self.fr } else { &self.en };
        let date = START + r.below((END - START) as u64) as i64;
        // A few senders write a lot; Gérard Lenoir writes about 0.2 %.
        let who = if r.below(500) == 0 {
            self.lenoir
        } else {
            let u = r.f64();
            ((u * u * u) * self.people.len() as f64) as usize % self.people.len()
        };
        let (from_name, from_addr) = self.people[who].clone();
        let to = self.people[r.below(self.people.len() as u64) as usize]
            .1
            .clone();
        let mut subject = String::new();
        if r.below(1000) == 0 {
            subject.push_str(if french {
                "Invitation : revue de sprint "
            } else {
                "Invitation: revue de sprint "
            });
            subject.push_str(&(r.below(60) + 1).to_string());
        } else {
            if r.below(3) == 0 {
                subject.push_str("Re: ");
            }
            let n = 3 + r.below(8) as usize;
            let mut s = String::new();
            self.sentences(&mut r, vocab, n, &mut s);
            subject.push_str(s.trim_end_matches(['.', ' ', '\n', '?']));
        }
        let body_words = (r.lognormal(110.0, 0.9) as usize).clamp(5, 3_000);
        let mut body = String::with_capacity(body_words * 7);
        body.push_str(if french { "Bonjour,\n\n" } else { "Hi,\n\n" });
        self.sentences(&mut r, vocab, body_words, &mut body);
        let (mut att_names, mut att_text) = (String::new(), String::new());
        if r.below(5) == 0 {
            let w = self.word(&mut r, vocab).to_owned();
            att_names = format!("{}-{}.pdf", fold_name(&w), r.below(10_000));
            let n = (r.lognormal(400.0, 1.0) as usize).clamp(20, 20_000);
            self.sentences(&mut r, vocab, n, &mut att_text);
        }
        Msg {
            id,
            date,
            from_name,
            from_addr,
            to,
            subject,
            body,
            att_names,
            att_text,
            unread: r.below(10) == 0,
        }
    }
}

impl Default for Corpus {
    fn default() -> Self {
        Self::new()
    }
}

fn fold_name(w: &str) -> String {
    owl_store::fold(w).trim().replace(' ', "-")
}
