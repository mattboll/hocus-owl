# Recette du Sprint 6 : le tri

Sur ta machine, dans ta session. Le compte de test d'abord, puis un vrai
compte (triage.md, section 16). Ce sprint change le courrier sur le
serveur, par un seul chemin : chaque geste est écrit dans le journal de
la copie avant de partir, avec de quoi l'annuler, puis le processus de
fond l'envoie, en deltas. Rien n'est jamais supprimé ni vidé ; les deux
seules suppressions permises sont un libellé « Plus tard » passé et vide
que hocus-owl a créé, et, dans ta copie, un mail que tu as mis à la
corbeille et que Gmail a purgé.

## 0. Les captures, d'abord

Chaque lot visible a laissé ses écrans, clair et sombre, français et
anglais, à comparer à la maquette (vue « Au Sprint 6 ») :

| Lot | Dossier |
|---|---|
| #94 les cases, la barre du lot, les toasts | `~/github/hocus-owl-target-b/shots/94/` (et `94-before/`, `94-after/`) |
| #95 Plus tard, la corbeille, les plis | `~/github/hocus-owl-target-b/shots/95/` |
| #96 la marque, les réglages du compte | `~/github/hocus-owl-target/shots/96/` |

## 1. Construire et lancer

```sh
cd hocus-owl            # sur sprint/6
export CARGO_TARGET_DIR=~/github/hocus-owl-target
~/github/hocus-panda-tools/capped cargo build --release --locked -p owl-daemon -p owl-cli -p owl-extract -p owl-reader -p owl-window
B=$CARGO_TARGET_DIR/release
```

Si un processus de fond d'un sprint précédent tourne, arrête-le d'abord
(`kill <son PID>`). Puis `$B/hocus-owl`. Le compte `Essai` (le compte de
test) est là depuis le Sprint 5.

## 2. Ce qui a été vérifié sans toi

Sur le compte de test, par les tests `gmail::` (lancés exprès, une fois),
chaque geste envoyé puis relu par une seconde connexion : Lu, Non lu,
Lire et ranger et son annulation, Remettre dans la boîte, un libellé
ajouté puis retiré, la marque et « Pas important », sur une conversation
de trois mails ; Plus tard revenu au bout de deux minutes, puis son
libellé du jour retiré de Gmail une fois passé et vide ; la corbeille et
« Remettre », libellés rendus ; `UNCHANGEDSINCE` respecté par Gmail ; le
téléphone qui range pendant qu'on marque lu ; et le processus de fond qui
envoie sur sa connexion IDLE. Aucune commande `EXPUNGE` ni `CLOSE`, rien
de refusé. Ce qu'ils ne voient pas, c'est la page web de Gmail : c'est
l'objet des étapes suivantes.

Ces tests ont laissé dans la boîte du compte de test quelques mails
« hocus-owl test … », rangés ou lus : tu peux les ignorer.

## 3. Le compte de test : chaque geste

Pour chacun, regarde aussitôt la page web de Gmail (onglet ouvert sur le
compte de test) et ton téléphone.

- **Lu** (`⇧I`) et **Non lu** (`⇧U`) sur une conversation : sur Gmail,
  elle passe en lu, puis en non lu. **À vérifier par toi** : après « Non
  lu », Gmail la montre-t-il en gras dans la boîte ? hocus-owl ne marque
  non lu que le mail le plus récent de la conversation (les tests l'ont
  vérifié par IMAP) ; dis si la page web suffit à la montrer non lue.
- **Lire et ranger** (`e`) : la conversation quitte la boîte, ici et sur
  Gmail, lue ; ses autres libellés restent.
- Le toast « « <sujet> » lue et rangée » et son **Annuler** : elle
  revient, non lue si elle l'était. `z` annule plus tard, un geste par
  appui, le plus récent d'abord, même après d'autres gestes.
- **Remettre dans la boîte**, depuis une recherche (`/`, puis la
  conversation rangée).
- Les cases : `x` coche, `⇧` + clic coche une plage, **Tout cocher** ;
  la barre du lot (« Lire et ranger », « Lu », « Plus tard »,
  « Corbeille ») ; dix cochées puis `e` : Gmail les voit partir en
  quelques secondes.
- Ouvrir un mail le marque lu, ici et sur Gmail.
- Un pli de courrier automatique : son « Lire et ranger » range tout le
  pli.

## 4. Hors ligne, puis de retour

Coupe le réseau, range deux conversations. Attendu : le toast « Ici
seulement pour l'instant : partira sur Gmail au retour du réseau »,
l'horloge sur leurs lignes, « 2 gestes attendent ici et partiront au
retour du réseau ». Rebranche : « Réseau revenu : 2 gestes faits sur
Gmail », et Gmail les a rangées.

## 5. Plus tard

`b` sur une conversation : « Ce soir » (avant 17 h), « Demain matin »,
« La semaine prochaine », « Choisir une date… ». Attendu : elle quitte la
boîte ; sur Gmail et le téléphone, le libellé `Plus tard/<la date>`.
À l'heure dite, si hocus-owl tourne : de retour en haut de la boîte,
« revenu », non lue. Si l'ordinateur était éteint à l'heure dite : au
démarrage suivant, « revenu en retard ». Pour une heure proche, demande-le
au secrétaire (étape 8) : « mets cette conversation à plus tard dans cinq
minutes ».

Le lendemain d'un retour, le libellé `Plus tard/<date>` vide disparaît de
Gmail : c'est la seule chose que hocus-owl supprime, et seulement les
libellés passés et vides qu'il a créés lui-même.

Depuis le téléphone, mets toi-même le libellé `Plus tard/<demain>` sur une
conversation : demain à 9 h, elle revient dans la boîte ici.

## 6. La corbeille

`#` sur une conversation : la feuille « Mettre 1 conversation à la
corbeille ? », puis **Mettre à la corbeille**. Attendu : elle est dans la
corbeille de Gmail ; ici, `in:trash` la trouve aussitôt, même avant
qu'elle soit partie, et les autres recherches ne la trouvent plus.
**Remettre** (ou Annuler) : elle revient dans la boîte avec ses
libellés, ici et sur Gmail.

## 7. La marque

Une conversation marquée importante par le secrétaire (étape 8) : le
point rouge, et sous le sujet « Important : marqué important par
secretaire ». **Pas important** retire la marque : le libellé
`Marqué important` quitte la conversation sur Gmail.

## 8. Le secrétaire, avec le droit de ranger

« Régler Essai », « Ce qu'ils peuvent faire » : **Aussi ranger, marquer
lu, mettre à plus tard**. Demande au secrétaire de ranger deux
conversations, d'en mettre une à plus tard dans cinq minutes, d'en
marquer une importante. Attendu : le toast « secretaire a … », que tu peux
annuler comme les tiens ; Gmail suit. Demande-lui de mettre un mail à la
corbeille : il ne peut pas, et le dit. « Tout couper » : ce qu'il avait
demandé et qui n'est pas encore parti est annulé.

## 9. Ce que Gmail a reçu

```sh
$B/hocus-owl status --wire
```

Attendu : à côté des lectures, des `UID STORE` (lu, rangé, libellés), des
`UID MOVE` (la corbeille et retour), peut-être un `DELETE` (un libellé
Plus tard passé et vide) ; **jamais `EXPUNGE` ni `CLOSE`**, et rien de
refusé.

## 10. Un vrai compte

D'abord **en lecture seule** : ouvre la fenêtre sur ton vrai compte, mais
n'ouvre aucun mail et ne fais aucun geste (ouvrir un mail le marque lu
désormais). Vérifie que la boîte, les recherches et les compteurs sont
ceux de Gmail, et que `status --wire` ne montre que des lectures
(`EXAMINE`, `FETCH`, `STATUS`, `IDLE`…), aucun `STORE`, `MOVE` ni
`DELETE`. Laisse « Ce qu'ils peuvent faire » sur **Lire seulement**.

Ensuite, quand tu le décides (section 16) : tes propres gestes à la main
pendant quelques jours, en regardant Gmail et le téléphone ; puis le droit
de ranger pour le secrétaire, et les autres agents un par un.

## 11. Limites connues

- **Non lu, gardé en haut** : « Non lu » marque bien non lu, ici et sur
  Gmail, et son toast dit « Non lu, gardé en haut », mais la conversation
  n'est pas encore gardée en haut de la boîte jusqu'à son ouverture
  (S14) : rien ne l'y met. À faire.
- La purge de Gmail au bout de 30 jours ne peut pas s'attendre : que ta
  copie efface alors ce que tu avais mis à la corbeille, et rien d'autre,
  est prouvé sur le banc d'essai seulement.

## 12. Revenir en arrière

Annuler (`z`) défait tes gestes un par un. Pour tout arrêter : ferme la
fenêtre, puis `kill <PID de hocus-owl-daemon>` ; les gestes en cours sont
finis avant qu'il s'arrête.
