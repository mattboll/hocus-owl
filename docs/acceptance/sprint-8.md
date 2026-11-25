# Recette du Sprint 8 : l'usage de tous les jours

Sur ta machine, dans ta session (daily-use.md, section 12). Le compte de
test (`Essai` ci-dessous) pour tout ce qui coupe, refuse ou envoie ; ton
vrai compte ensuite, pour la semaine d'usage. Chaque message que tu
envoies pendant cette recette va **à l'adresse du compte de test
elle-même**.

Ce sprint apporte : le paquet `.deb` et le démarrage avec la session, la
mise à jour sur place, les notifications des mails importants (Ranger,
Dans 3 h, Annuler), une connexion qui expire dite fenêtre fermée, un
envoi refusé dit fenêtre fermée, les liens `mailto:`, les infobulles,
Tab dans la fenêtre d'écriture, le point de la chouette (ce qui est
nouveau depuis ton dernier regard) et l'élagage de ce que les copies
gardent. La chouette elle-même ne change pas (#82, hors du sprint).

## 0. Les captures, d'abord

Clair et sombre, français et anglais, à comparer à la maquette (vue « Au
Sprint 8 »). Elles sont dans le dossier de travail de la session
(`/tmp/claude-1000/-home-mbollot-github-hocus-owl/73ad08a6-1afb-4922-a4de-5ec1e6dc9228/scratchpad/`,
noté `$S` ici) ; un redémarrage les efface, je les refais sur demande.

| Quoi | Où |
|---|---|
| La chouette et son point : rien, bleu, ambre, rouge, à 16, 24 et 48 px | `$S/shots/tray/owl-*.png`, `sheet-*.png` |
| Ce qu'ouvre une notification : la feuille « Se reconnecter », la Boîte d'envoi avec l'envoi en tête | `$S/shots/notified-reconnect-*`, `notified-outbox-*` |
| Les liens `mailto:` : depuis un mail, depuis le bureau, le choix « De » | `$S/shots/mailto-*` |
| La barre d'envoi dans chaque état, Brouillons, Boîte d'envoi | `$S/shots/writing-*` |
| Les infobulles : Transférer, Plus tard sur une ligne, le ✕ d'un destinataire, Fermer, « + » | `$S/shots-lot/tips-*` |
| Tab dans la fenêtre d'écriture : un bouton atteint, entouré | `$S/shots-lot/tab-ringed-*` |

## 1. Ce qui a été vérifié sans toi

Sur le banc (Dovecot, la couche Gmail, le serveur SMTP de test), à
chaque lot : chaque section de la spec a ses tests, lancés 20 fois de
suite sous charge quand ils dépendent du temps.

Sur le compte de test, par les tests `gmail::` (lancés exprès, une fois),
le geste lu ensuite par une seconde connexion :

- le « Ranger » de deux notifications, puis l'Annuler de la première :
  elle revient dans la boîte, non lue ; la seconde reste rangée et lue ;
- le « Dans 3 h » d'une notification : le mail sort de la boîte sous
  l'étiquette du jour (`Plus tard/AAAA-MM-JJ`), puis son Annuler le
  remet dans la boîte, non lu, sans l'étiquette ; le lendemain, pour
  l'envoyeur, l'étiquette vide est retirée de Gmail ;
- une connexion refusée (un jeton inventé par le test, que Gmail refuse :
  le compte GNOME n'est jamais touché) : le compte dit « à reconnecter »
  et ne réessaie plus ; un « Ranger » et un envoi faits pendant ce temps
  attendent, rien n'est soumis ; le vrai jeton rendu et « Se
  reconnecter » : le geste arrive sur Gmail, l'envoi part **une fois** et
  Gmail en a **une seule copie** ;
- l'élagage, un mois plus tard, sur la copie du compte de test : les
  gestes anciens retirés, puis la vérification de la copie (chaque
  fichier intact, aucun message abîmé) ;
- aucune commande `EXPUNGE` ni `CLOSE`, rien de refusé par les gardes.

Ces tests ont laissé dans le compte de test quelques mails « hocus-owl
test … », rangés (hors de la boîte) : tu peux les ignorer ou les
supprimer.

## 2. Installer le paquet

La première fois, par-dessus ton lancement à la main :
[package.md](package.md), sections 1 et 2. Ensuite, tout passe par le
paquet ; plus de `kill` ni de relance à la main.

## 3. Le démarrage avec la session

1. Redémarre l'ordinateur et ouvre ta session, sans rien lancer.
   Attendu : la chouette est dans la barre, **sans fenêtre** ;
   `hocus-owl status` dit « systemd service ».
2. Un clic sur la chouette : la fenêtre s'ouvre, au premier plan. Un
   second clic, la fenêtre au premier plan : elle se ferme. Fenêtre
   derrière une autre : un clic la ramène devant.
3. Survole la chouette : une ligne par compte qui te prévient,
   « Essai : rien de nouveau ».

## 4. Une mise à jour

[package.md](package.md), section 3, avec un deuxième paquet que je te
construis (ou toi : la commande de sa section 1). Avant `sudo dpkg -i` :
un envoi tenu (Envoyer, puis l'installation dans les 10 s) et la
fenêtre d'écriture ouverte sur un brouillon. Attendu, en quelques
secondes : `hocus-owl status` dit la nouvelle version, la fenêtre
revient seule avec son brouillon, l'envoi part une fois.

## 5. Les notifications d'un mail important

Dans les réglages du compte `Essai` : « Me prévient ». Fenêtre fermée.

1. Depuis ton téléphone (ton vrai compte), écris **au compte de test
   directement** (son adresse en À, pas en copie). Attendu, dans la
   minute : une notification « <toi> » avec l'objet, sans le texte, et
   ses boutons « Dans 3 h » et « Ranger » ; la chouette a un point
   **rouge** ; son infobulle « Essai : 1 nouveau, dont 1 important ».
2. **Ranger**. Attendu : la petite notification « Lue et rangée » et son
   **Annuler** ; dans Gmail, le mail est lu et hors de la boîte.
3. **Annuler** (dans les secondes qui suivent). Attendu : dans Gmail, le
   mail revient dans la boîte, non lu.
4. Un second mail de la même façon, puis **Dans 3 h**. Attendu :
   « Revient à <heure> » et son Annuler ; dans Gmail, le mail sort de la
   boîte avec l'étiquette `Plus tard/<date du jour>`. Laisse-le : trois
   heures plus tard, il revient en haut de la boîte, et la chouette le
   dit de nouveau.
5. Un troisième mail, puis **un clic sur la notification** elle-même.
   Attendu : la fenêtre s'ouvre, **au premier plan**, sur cette
   conversation ; la notification se ferme ; le point de la chouette
   s'éteint (tu as regardé).
6. Un mail qui ne t'est pas écrit directement (une lettre d'information,
   ou toi en copie) : pas de notification, et un point **bleu**
   (« Essai : 1 nouveau »), qui s'éteint quand tu ouvres la fenêtre.

## 6. Une connexion retirée puis rendue

Le compte de test seulement, dans les réglages de GNOME (sous
Hocuspanda :
`XDG_CURRENT_DESKTOP=GNOME gnome-control-center online-accounts`).
Fenêtre fermée.

1. Dans le compte Google du compte de test, coupe **Courrier**.
   hocus-owl le remarque à sa prochaine connexion : coupe le Wi-Fi
   quelques secondes, puis rallume-le (sinon, il le remarque au
   renouvellement du jeton, dans l'heure). Attendu : la notification
   « Essai : à reconnecter », « Le courrier est coupé pour ce compte dans
   les comptes en ligne de GNOME. » et son bouton « Se reconnecter » ;
   la chouette a un point **ambre**, son infobulle « Essai : à
   reconnecter ». Une seule notification, même si tu recoupes le Wi-Fi.
2. **Se reconnecter** dans la notification. Attendu : la fenêtre s'ouvre
   sur `Essai`, la feuille de reconnexion par-dessus ; la notification
   se ferme (tu regardes le compte). Ferme la feuille (Échap) sans te
   reconnecter.
3. Pendant ce temps, dans la fenêtre : range un mail (`e`), et envoie un
   message à toi-même. Attendu : le mail disparaît de la boîte tout de
   suite ; la barre d'envoi dit « En attente d'envoi : Essai doit être
   reconnecté » ; dans Gmail, rien ne bouge. Referme la fenêtre.
4. Rallume **Courrier** dans les réglages de GNOME. Attendu, en quelques
   secondes, sans rien toucher d'autre : le compte se reconnecte seul,
   la notification se ferme, le point ambre s'éteint ; dans Gmail, le
   mail est rangé et le message est arrivé **une fois** (boîte et
   Envoyés).

## 7. Un envoi refusé, fenêtre fermée

Gmail refuse à l'envoi un message qui porte un fichier `.bat`. Écris à
toi-même, joins un petit fichier texte renommé `essai.bat`, Envoyer,
puis ferme la fenêtre dans les 10 secondes.

Attendu : la notification « Pas parti : ton message à gmail.com » (le
domaine, faute de nom), l'objet et « Gmail l'a refusé. », sans bouton.
Un clic : la fenêtre s'ouvre sur la Boîte d'envoi, la barre de cet envoi
en tête, avec les mots de Gmail. Choisis « Garder en brouillon » : la
notification se ferme. Si Gmail l'accepte malgré tout (il change
parfois ses règles), dis-le moi : les tests du banc couvrent ce cas.

## 8. Les liens `mailto:`

1. **Dans un mail** : un lien `mailto:` dans un mail du compte de test
   (écris-en un depuis Gmail : un lien vers ton adresse). Survol :
   « Écrire à <adresse> » en bas. Un clic : un nouveau message depuis ce
   compte, À rempli.
2. **Depuis le bureau** : choisis hocus-owl comme application de
   courrier dans les applications par défaut de ton bureau (hocus-owl ne
   le fait jamais lui-même). Puis, dans Firefox, un lien `mailto:` (par
   exemple
   `mailto:<adresse du compte de test>?subject=Essai&body=Bonjour&bcc=x@example.com`
   tapé dans la barre d'adresse). Attendu : la fenêtre d'écriture,
   objet et texte remplis, la ligne « Pas repris de ce lien : une copie
   cachée », et « De : <compte> ▾ » à choisir tant que tu n'as rien
   tapé. Rien ne part sans toi.

## 9. Les infobulles et Tab

1. Survole les boutons sans mots : Transférer dans le lecteur, Plus tard
   sur une ligne, le « + » des comptes, le ✕ d'un destinataire, Fermer
   la fenêtre d'écriture. Attendu : ce qu'ils font, et leur touche
   (« Transférer `f` »).
2. Dans une fenêtre d'écriture : **Tab** passe de À à Cc (s'il est
   affiché), Objet, le texte, le ✕ de chaque fichier, puis les boutons
   du bas, entourés de la couleur du compte ; **Maj+Tab** revient en
   arrière ; **Entrée** ou **Espace** sur un bouton entouré l'appuie.
   Un destinataire à moitié tapé devient une pastille quand Tab le
   quitte.

## 10. L'élagage

Dix minutes après le démarrage du processus de fond (après une mise à
jour ou à l'ouverture de ta session) : `hocus-owl status`. Attendu,
sous chaque compte, une ligne « Pruned <il y a combien> ago: <n>
records, <n> drafts, <taille>. » (le processus de fond parle anglais).
Puis
`hocus-owl check` : aucun fichier abîmé. Ensuite, un élagage par jour.

## 11. Une semaine d'usage

Ton vrai compte en « Me prévient », la fenêtre fermée la plupart du
temps. Note ce qui te gêne : une notification de trop ou qui manque, un
point qui ne s'éteint pas, la fenêtre qui ne vient pas devant, un lien
`mailto:` qui n'ouvre rien, un envoi resté bloqué sans qu'on te le dise.
Chaque mise à jour que je te donne passe par `sudo dpkg -i`.

## 12. Limites connues

- Une connexion coupée dans les réglages de GNOME n'est remarquée qu'à
  la prochaine connexion de hocus-owl (dans l'heure, ou au retour du
  réseau) ; une fois remarquée, son retour l'est en quelques secondes
  (#167).
- Les heures calmes (ne pas déranger) sont celles du bureau : hocus-owl
  n'en a pas à lui (S11 abandonné).
- La chouette garde son dessin (#82 hors du sprint).
- Toujours Gmail seulement pour envoyer, les brouillons sur cet
  ordinateur seulement (la coupe du Sprint 7).

## 13. Revenir en arrière

`sudo dpkg -r hocus-owl` arrête le processus de fond (package.md,
section 4). Les copies sont passées au schéma 0013 (élagage) : une
version plus ancienne de hocus-owl ne peut plus les ouvrir.
