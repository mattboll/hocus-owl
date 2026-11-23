# Recette du Sprint 5 : la fenêtre, en lecture

Sur ta machine, dans ta session. Le compte de test d'abord, puis un vrai
compte. Un compte par les comptes en ligne de GNOME, un autre par « Un
serveur IMAP ». La fenêtre ne fait que lire : rien ne change sur Gmail,
et ouvrir un mail ne le marque pas lu (window-reading.md).

Les commandes `hocus-owl dev …` et `hocus-owl copy pause|resume` n'existent
plus : la fenêtre les remplace.

## 0. Les captures, d'abord

Chaque lot a laissé ses écrans, clair et sombre, français et anglais, à
comparer à la maquette (vue « Au Sprint 5 ») :

| Lot | Dossier |
|---|---|
| #68 la coque et le kit | `~/github/hocus-owl-target/shots/68/` |
| #69 la barre latérale et les états | `~/github/hocus-owl-target/shots/69/` |
| #70 la liste | `~/github/hocus-owl-target/shots/70/` |
| #71 le lecteur | `~/github/hocus-owl-target-b/shots/71/` |
| #72 la recherche | `~/github/hocus-owl-target/shots/72/` |
| #73 ajouter un compte, se reconnecter | `~/github/hocus-owl-target-b/shots/73/` |
| #74 les réglages d'un compte | `~/github/hocus-owl-target-b/shots/74/` |
| #75 les raccourcis (`?`) | `~/github/hocus-owl-target-b/shots/75/` |
| l'icône de la barre | `~/github/hocus-owl-target-b/shots/tray/` |

## 1. Construire et lancer

```sh
cd hocus-owl            # sur sprint/5
export CARGO_TARGET_DIR=~/github/hocus-owl-target
~/github/hocus-panda-tools/capped cargo build --release --locked -p owl-daemon -p owl-cli -p owl-extract -p owl-reader -p owl-window
B=$CARGO_TARGET_DIR/release
```

Si un processus de fond d'un sprint précédent tourne, arrête-le d'abord
(`kill <son PID>`). Puis :

```sh
$B/hocus-owl
```

La fenêtre s'ouvre et démarre le processus de fond s'il ne tourne pas.
Un second `$B/hocus-owl` ramène la même fenêtre, sans en ouvrir une
autre. La fermer laisse le processus de fond, la copie et l'icône de la
barre tourner.

## 2. Le compte de test, par les comptes de GNOME

Sans compte, la feuille « Ajouter un compte » s'ouvre seule. Choisis le
compte de test sous « Un compte des comptes en ligne de ton bureau »,
**Se connecter**, nomme-le `Essai`, choisis une couleur et « Me
prévient », **Suivant**. « Avant de copier » dit le nombre de mails, la
place, la durée, et « Rien ne change sur Gmail ». **Commencer la copie**.

Attendu : la fenêtre prend la couleur du compte ; le panneau de copie,
en bas de la barre latérale, passe ses trois étapes ; la pastille d'état
finit sur « À jour ». (Si `Essai` existait déjà depuis le Sprint 3, il
est là au lancement : rien à ajouter.)

## 3. Lire

- La boîte par date, « Aujourd'hui », « Hier »… ; le courrier
  automatique d'une même source, à partir de deux conversations, replié
  sous son titre.
- `j` `k` d'une conversation à l'autre, `Entrée` ouvre, `→` `←` déplient
  et replient un pli, `u` ou `Échap` reviennent à la liste ; `?` montre
  tous les raccourcis.
- Un mail mis en page s'affiche tel quel, ses images à distance
  bloquées : « Afficher pour ce mail ». `t` donne son texte brut.
- Le pointeur sur un lien : en bas à gauche, sa vraie cible. Un lien
  dont le texte nomme un autre domaine : la feuille « Ce lien ne va pas
  où il le dit ».
- Une pièce jointe : « Ouvrir » ou « Enregistrer… ».

Depuis ton téléphone, regarde le mail que tu viens d'ouvrir : il est
toujours non lu.

## 4. Chercher

`/`, tape un mot puis `Entrée` : les résultats remplacent la liste, par
jour puis par année, avec leurs puces ✕. « Tous les comptes » cherche
partout. Essaie `devis OR facture` : refusé, en clair, avec ce qui
marche. `Échap` revient à la boîte.

## 5. Régler

« Régler Essai », en bas des comptes : change le nom, la couleur (la
fenêtre suit), la présence ; ce que les agents peuvent lire ; ajoute un
expéditeur à mettre à part, « Voir lesquelles ». « Tout couper » puis
« Rebrancher ». Chaque changement est dans
`~/.config/hocus-owl/config.toml` aussitôt, écrit par le processus de
fond.

## 6. L'icône de la barre

Avec « Me prévient », un point bleu quand un mail non lu attend ; envoie
au compte de test, depuis une autre adresse, un mail écrit à toi seul :
le point devient rouge. Un clic sur l'icône ouvre la fenêtre sur ce
compte.

## 7. Un vrai compte, par un serveur IMAP

« Ajouter un compte » (le `+` de la barre latérale), « Un serveur IMAP »,
ton adresse : le serveur est trouvé. Gmail demande un mot de passe
d'application : « Le créer » ouvre la page de Google, colle-le,
**Se connecter**, nomme le compte, « À la demande » si tu veux, puis la
copie.

## 8. Gmail inchangé

Sur le web de Gmail et sur ton téléphone : les non-lus restent non lus,
rien n'a bougé, aucun libellé n'a changé. Dans un terminal :

```sh
$B/hocus-owl status --wire
```

Attendu : des lectures seulement (`EXAMINE`, `FETCH`, `STATUS`…), jamais
`STORE`, `MOVE`, `COPY`, `APPEND` ni `EXPUNGE`. Si le système refuse au
lecteur ses espaces de noms, `status` le dit sur une dernière ligne.

## 9. Revenir en arrière

« Régler <compte> », « Retirer… » : garder la copie (par défaut) ou
l'effacer. Ni Gmail ni les comptes de GNOME ne sont touchés. Pour tout
arrêter : ferme la fenêtre, puis `kill <PID de hocus-owl-daemon>`.
