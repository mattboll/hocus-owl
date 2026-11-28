# Recette du Sprint 9 : l'ouverture

Sur ta machine, dans ta session (opening.md, section 7). Deux comptes de
test : `Essai`, le compte Gmail de test, et le compte Fastmail de test
(à toi de le créer, avec un mot de passe d'application : opening.md,
section 10). Chaque message que tu envoies pendant cette recette va **à
l'adresse du compte qui l'envoie, ou à l'autre compte de test**, jamais
ailleurs.

Ce sprint apporte : le nom affiché, **Hocus Owl** ; Gmail sans les
comptes en ligne de GNOME, par un mot de passe d'application ; un
serveur de courrier autre que Gmail (IMAP et SMTP trouvés depuis
l'adresse), lu, rangé, et maintenant **envoyé depuis**, avec sa copie
dans Envoyés ; le mouvement de la maquette dans la fenêtre, immobile
quand le bureau demande moins d'animations ; la passe de finition (les
boutons du lecteur en pied, #181 ; lu et non lu distingués, #182) ; le
dépôt prêt à être public (README, CONTRIBUTING, SECURITY, les scans,
les licences des crates dans le paquet). Ni notre propre connexion
Google (#16) ni le Flatpak (#147) : « Someday, maybe ».

## 0. Les captures, d'abord

Clair et sombre, à comparer à la maquette (vue « Au Sprint 9 ») : les
deux captures du README (`docs/screenshots/light.png`, `dark.png`). Les
autres (la feuille « Un serveur de courrier », la barre d'envoi sur un
serveur simple, la liste lue et non lue, le lecteur et sa barre du bas)
se refont sur demande, sur le monde de la maquette :
`OWL_SHOTS=/tmp/shots cargo nextest run -p owl-window shots:: --run-ignored only`.

## 1. Ce qui a été vérifié sans toi

Sur le banc, à chaque lot : chaque section de la spec a ses tests.

- L'envoi depuis un serveur simple : Dovecot sans la couche Gmail, le
  serveur SMTP de test sur 587 en STARTTLS, la connexion par mot de
  passe ; la copie ajoutée dans Envoyés **une fois**, même coupée au
  milieu ; un serveur qui garde sa propre copie reconnu au premier
  envoi ; un serveur sans chiffrement, sans connexion par mot de passe
  ou au certificat refusé : rien ne part, et c'est dit.
- Les serveurs trouvés depuis l'adresse (des réponses DNS de test,
  jamais le vrai DNS), Outlook refusé en mots, « Modifier les
  serveurs » essayé avant d'être gardé.
- Le mouvement image par image, et rien qui bouge avec le mouvement
  réduit.
- Le parcours de la fenêtre sur un serveur simple, du début à la fin,
  sans rien changer sur le serveur (`read_only::`).
- Les scans du dépôt sur chaque commit du sprint (aucun secret, aucune
  adresse réelle).

## 2. Installer le paquet

Comme au Sprint 8 : le paquet que je te construis
(`packaging/deb/build.sh`, qui demande maintenant `cargo-about`), puis
`sudo dpkg -i` toi-même ([package.md](package.md), section 3). Les
copies passent au schéma 0014 à la première ouverture.

Attendu : `hocus-owl status` dit la nouvelle version ;
`zless /usr/share/doc/hocus-owl/THIRD-PARTY.md.gz` liste la licence de
chaque crate des cinq programmes.

## 3. Le nom : Hocus Owl

1. La fenêtre : son titre, et le nom de la marque en haut, « Hocus
   Owl ».
2. La chouette dans la barre : son infobulle commence par « Hocus Owl ».
3. Une notification (un mail important au compte de test, comme au
   Sprint 8) : elle vient de « Hocus Owl ».
4. Le lanceur de ton bureau : « Hocus Owl », avec l'icône de la
   chouette.
5. Ce qui se tape ou se garde ne change pas : la commande `hocus-owl`,
   `hocus-owl --version`, les dossiers, le service `hocus-owl.service`.

## 4. Gmail par un mot de passe d'application

D'abord, dans le compte Google de test : la validation en deux étapes,
puis un mot de passe d'application (opening.md, section 10).

1. Retire `Essai` de Hocus Owl : « Régler Essai », « Retirer… », « L'effacer
   de cet ordinateur ». Attendu : « Aucun mail n'est supprimé sur le
   serveur » ; le compte reste dans les comptes en ligne de GNOME.
2. « + », puis « Ou un serveur de courrier ». Tape l'adresse du compte
   de test. Attendu : « Serveurs : imap.gmail.com · smtp.gmail.com:465,
   trouvés depuis l'adresse », et « Gmail demande un mot de passe
   d'application, pas celui du compte (validation en deux étapes
   d'abord). » avec « Le créer », qui ouvre la page de Google.
3. Un mauvais mot de passe d'abord. Attendu : « Gmail a refusé le mot de
   passe d'application… », en mots.
4. Le bon mot de passe, puis le nom `Essai` et le départ de la copie.
   Attendu : la copie avance comme au premier jour ; « Régler Essai »
   dit « par un mot de passe d'application, dans le trousseau ».
5. Lis un mail, range-le (`e`) : il quitte la boîte dans Gmail. Puis
   écris à l'adresse du compte de test elle-même : il part une fois, et
   Gmail n'en garde **qu'une copie** dans Envoyés.

Après la recette, tu peux le laisser ainsi ou le remettre par les
comptes en ligne de GNOME (le retirer, puis l'ajouter depuis la liste
des comptes de GNOME).

## 5. Un serveur de courrier : le compte Fastmail de test

1. « + », « Ou un serveur de courrier », l'adresse Fastmail. Attendu :
   « imap.fastmail.com · smtp.fastmail.com:465, trouvés depuis
   l'adresse », et « Fastmail demande un mot de passe d'application, pas
   celui du compte. » avec « Le créer ».
2. « Modifier » : trois champs, Serveur IMAP, Serveur SMTP, Identifiant
   (l'adresse). Ne change rien.
3. Le mot de passe d'application, puis le nom et la couleur, puis le
   départ de la copie. Attendu : la copie se fait ; la boîte se lit
   comme celle de Gmail.
4. « Régler <compte> » : « imap.fastmail.com · smtp.fastmail.com:465 ·
   par un mot de passe d'application, dans le trousseau », « Modifier
   les serveurs », « Ranger met dans : Archive », « Les envoyés vont
   dans : Sent ».
5. Range un mail (`e`). Attendu : dans le webmail de Fastmail, il est
   dans Archive.
6. Depuis Gmail (le compte de test), écris au compte Fastmail ; dans
   Hocus Owl, réponds-y (`r`), Envoyer. Attendu : la barre d'envoi, son
   Annuler pendant 10 s, puis « Envoyé » ; le mail arrive dans le compte
   Gmail de test ; dans le dossier Sent de Fastmail, **une** copie, lue.
   S'il y en a deux après ce premier envoi, c'est Fastmail qui garde la
   sienne : Hocus Owl le note et n'en ajoute plus. Envoie un second
   message pour le vérifier : une seule copie.
7. Une adresse chez Microsoft (n'importe quelle adresse en `@outlook.com`, rien n'est
   envoyé) dans « Un serveur de courrier ». Attendu : « Outlook et
   Microsoft 365 demandent une connexion Microsoft, que Hocus Owl ne
   sait pas encore faire. »

## 6. Le mouvement, et le mouvement réduit

1. Range des mails, mets-en un à plus tard, puis Annuler. Attendu : la
   ligne glisse à droite et s'efface, puis la place se referme ;
   l'Annuler la ramène depuis la droite, avec une lueur de la couleur du
   compte. Un mail qui arrive descend un peu et s'allume. Les feuilles,
   les petites notifications et la barre d'envoi montent en
   apparaissant. Rien d'autre ne bouge : ni le défilement du lecteur, ni
   la fenêtre d'écriture.
2. Demande moins d'animations au bureau :
   `gsettings set org.gnome.desktop.interface enable-animations false`.
   Attendu, sans relancer : plus rien ne bouge ; tout montre sa fin
   d'un coup ; la barre d'envoi compte « Part dans 7 s » en texte.
   Remets-le (`… enable-animations true`) : le mouvement revient. Si la
   fenêtre ne suit pas, c'est le portail de Hocuspanda, qui ne sert pas
   encore ce réglage (section 10).

## 7. La finition

1. **Le lecteur** (#181) : Répondre, Répondre à tous et Transférer sont
   dans une barre en bas du lecteur, toujours visible ; Répondre à tous
   rempli de la couleur du compte quand le mail a d'autres
   destinataires, sinon Répondre ; en haut, Plus tard, Ranger, Non lu,
   Pas pour les agents. Aucun bouton ne montre sa touche : elle est dans
   l'infobulle, en mots (« Maj+U », « Ctrl+Entrée »). La colonne
   s'élargit avec la fenêtre ; le défilement va plus vite.
2. **La liste** (#182) : plus de cartes. Un non-lu est allumé (gras, son
   avatar en couleur, un trait de la couleur du compte à gauche et un
   fondu) ; un lu est grisé ; une ligne cochée a un anneau de la couleur
   du compte, qui laisse voir si elle est lue ; la ligne ouverte est
   reliée au lecteur. Une conversation repliée suit la même règle.
3. **Le reste** : rien d'ouvert, le lecteur dit « Rien d'ouvert » et ses
   touches ; la feuille des touches (`?`) montre les suites de deux
   touches en deux touches ; hors ligne, le nuage barré ; le menu « De »
   met le point de couleur de chaque compte ; sans les comptes de GNOME,
   le bandeau propose « Un serveur de courrier ».

## 8. Le dépôt public

1. Lis le dépôt comme un nouveau venu, depuis son README sur GitHub : ce
   que c'est, ce qu'il ne fait jamais, l'installation, la connexion, la
   ligne MCP, la licence ; puis CONTRIBUTING.md et SECURITY.md ; les
   deux modèles d'issue (bug, idée).
2. Les scans (il faut `gitleaks` et `gh`) :
   `packaging/scan.sh --all /tmp/scan-public` (un dossier qui n'existe
   pas encore). Attendu : aucun secret ; relis la liste des adresses
   trouvées contre les tiennes et celle du compte de test.
3. À toi seul, avant de rendre le dépôt public : « Hocus Owl » vérifié
   dans les registres de marques (EUIPO, INPI), puis le passage en
   public.

## 9. Une semaine d'usage

Tes vrais comptes comme avant, le compte Fastmail de test à côté. Note
ce qui te gêne : un mouvement de trop ou trop lent, une ligne lue ou non
lue mal dite, un envoi depuis Fastmail resté bloqué, une copie en double
dans Sent.

## 10. Limites connues

- Les brouillons restent sur cet ordinateur, pour tous les comptes
  (Sprint 10).
- Outlook et Microsoft 365 : refusés en mots (la connexion Microsoft
  n'est pas faite).
- Un envoi incertain sur un serveur qui ne garde pas sa copie demande
  tout de suite (Renvoyer, Garder en brouillon) : rien ne peut y être
  vérifié.
- Yahoo ne publie pas ses serveurs : `imap.mail.yahoo.com` se tape dans
  « Modifier ».
- Un compte Google sans mot de passe d'application (compte
  d'organisation, protection avancée) : seulement par les comptes de
  GNOME, jusqu'à notre propre connexion Google (#16).
- Le portail de Hocuspanda ne sert pas encore le mouvement réduit (un
  ticket de Hocuspanda) ; celui de GNOME, si.

## 11. Revenir en arrière

`sudo dpkg -r hocus-owl` arrête le processus de fond (package.md,
section 4). Les copies sont passées au schéma 0014 (la copie dans
Envoyés) : une version plus ancienne ne peut plus les ouvrir.
