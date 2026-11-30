# Recette du Sprint 10 : écrire mieux

Sur ta machine, dans ta session (richer-writing.md, writing.md). Le
compte Gmail de test, `Essai`, et ton vrai compte pour les alias
seulement. Chaque message que tu envoies pendant cette recette va **à
ta propre adresse, ou à l'autre de tes adresses**, jamais ailleurs.

Ce sprint apporte : les brouillons sur Gmail (et sur un serveur qui sait
MOVE), avec le conflit quand un brouillon change ailleurs ; les
brouillons des agents par MCP, et « Tout couper » ; les suggestions de
destinataires ; une signature par adresse, avec une image ou en HTML,
reprise de Gmail ; les alias de Gmail (« Envoyer des e-mails en tant
que ») ; le texte mis en forme (gras, italique, souligné, couleur,
listes, liens, citations) ; le défilement cinétique ; les fichiers
déposés dans le composeur ; l'écriture par IBus et le collage HTML sous
Wayland.

## 0. Ce qui a été vérifié sans toi

Sur le banc, à chaque lot : chaque section de la spec a ses tests
(Dovecot, seul ou derrière la couche Gmail ; le serveur SMTP de test).

Sur le compte Gmail de test (`gmail::`, le 30 novembre) :

- un brouillon mis en forme envoyé dans Brouillons, relu avec son gras ;
  remplacé, l'ancien dans la Corbeille, le libellé que le « téléphone »
  lui avait mis reporté sur le nouveau ; « Supprimer » : Brouillons
  vide, la version dans la Corbeille ;
- le « téléphone » remplace le brouillon pendant qu'il change ici : le
  conflit est levé, rien n'est ajouté ; « Garder celle-ci » envoie la
  nôtre et range l'autre dans la Corbeille ;
- ta signature au logo, trouvée dans le mail que tu as envoyé de la page
  de Gmail, puis envoyée avec un logo, à l'adresse du compte de test.
  Son logo est une image à distance (pas chez googleusercontent) : la
  fenêtre la télécharge au moment de « La garder » (étape 2) ;
- aucun `EXPUNGE`, aucun `CLOSE`, rien de refusé par nos gardes.

Pas d'alias sur le compte de test (ton choix : le banc seulement) : ils
s'essaient sur ton vrai compte, étape 3.

## 1. Installer le paquet

Comme au Sprint 9 : le paquet que je te construis
(`packaging/deb/build.sh`), puis `sudo dpkg -i` toi-même
([package.md](package.md), section 3). Les copies passent au nouveau
schéma à la première ouverture.

Attendu : `hocus-owl status` dit la nouvelle version.

## 2. La signature, reprise de Gmail

Sur `Essai` (où tu as mis une signature au logo, et envoyé un mail de la
page de Gmail le 29 novembre).

1. Les réglages d'`Essai`, « Signature de … », « Reprendre ta signature
   de Gmail ». Attendu : « Je cherche dans tes mails envoyés… », puis
   l'aperçu, d'où elle vient (« Dans ton mail du 29 nov. … écrit sur
   Gmail »), et la ligne de l'image à distance, avec son hôte.
2. « Une autre » : la suivante plus ancienne, ou rien de plus s'il n'y
   en a qu'une. « La plus récente » revient.
3. « La garder ». Attendu : le logo téléchargé une fois ; s'il échoue,
   c'est dit, et la signature est gardée sans.
4. Un nouveau mail : la signature est sous le texte, dessinée comme elle
   partira ; ✕ la retire de ce mail seulement.
5. Envoie-le à l'adresse d'`Essai`. Regarde-le **sur la page de Gmail et
   sur ton téléphone** : le logo s'affiche sans demander à charger des
   images (il est joint au mail).
6. Le texte de la signature n'a pas de barre de mise en forme : une
   signature riche vient de Gmail, d'un HTML collé (« HTML… ») ou d'une
   image (« Image… »).

## 3. Les alias, sur ton vrai compte

1. Les réglages de ton compte, « Tes adresses ». Attendu : les adresses
   trouvées dans Envoyés (« trouvée dans Envoyés · n mails, le dernier
   le … »), à cocher par toi ; rien n'est proposé dans « De » avant.
2. Coche ton alias, « Proposer ». Un nouveau mail : « De » le propose.
3. « Ajouter une adresse… » avec une adresse inventée chez un autre
   fournisseur (`moi@exemple.example`) : refusée, « Seulement une
   adresse en @… ».
4. Un mail **de ton alias à toi-même**. Regarde-le sur la page de Gmail
   et sur ton téléphone : il vient de l'alias, sans « de la part de ».
5. Si Gmail a remplacé l'expéditeur, la fenêtre le dit (« Gmail l'a
   remplacée par … ») et dit où l'ajouter dans les réglages de Gmail.

## 4. Les mises en forme, vues ailleurs

1. Un nouveau mail à l'adresse d'`Essai`, avec : un mot en gras, un en
   italique, un souligné en couleur, une liste à puces sur deux niveaux,
   une liste numérotée, un lien (Ctrl+K), une citation.
2. Envoie. Regarde-le **sur la page de Gmail et sur ton téléphone** :
   chaque format comme dans le composeur ; la couleur seule disparaît
   dans la partie texte (vue « Afficher l'original » de Gmail).
3. Une réponse à un mail sans partie HTML commence en « Texte brut » ;
   le passage au texte brut reste possible pour chaque mail.

## 5. Un brouillon sur deux appareils

1. Commence un mail à toi-même dans Hocus Owl, ferme le composeur.
   Attendu : il est dans les brouillons de la page de Gmail en moins
   d'une minute.
2. Modifie-le sur ton téléphone, sans toucher à Hocus Owl. Attendu : en
   moins d'une minute, Hocus Owl montre ta version du téléphone, sans
   rien demander.
3. Rouvre-le dans Hocus Owl et change une ligne ; avant qu'il parte,
   change-le aussi sur le téléphone. Attendu : « Ce brouillon a aussi
   changé ailleurs », les deux versions côte à côte ; essaie « Garder les
   deux » (deux brouillons sur Gmail), puis « Garder celle-ci » sur un
   autre.
4. Mets une étoile ou un libellé au brouillon sur la page de Gmail, puis
   modifie-le dans Hocus Owl. Attendu : la nouvelle version garde
   l'étoile et le libellé.
5. « Supprimer » un brouillon : il passe dans la Corbeille de Gmail ;
   « Annuler » le ramène.

## 6. Les brouillons des agents, « Tout couper »

1. Ton agent (par MCP) prépare une réponse sur `Essai`. Attendu : une
   annonce « <ton agent> a préparé un brouillon : « … » » ; la
   conversation porte « brouillon d’un agent » ; ouvert, le brouillon
   commence par « Préparé par <ton agent> (MCP) » ; rien ne part sans
   toi.
2. Ouvre-la, envoie-la toi-même : elle part.
3. « Tout couper ». Attendu : « Les agents sont coupés, dans tous les
   comptes » ; ton agent est refusé, en mots ; « Rebrancher » le rend.

## 7. Les suggestions

Dans « À », tape les premières lettres d'une personne à qui tu as écrit.
Attendu : elle est proposée ; les personnes à qui tu écris passent
avant celles qui t'ont seulement écrit.

## 8. Le défilement, les fichiers, la saisie

1. Le pavé tactile, deux doigts, un geste rapide dans la liste et dans
   un long mail : la liste glisse puis ralentit ; un doigt posé l'arrête.
   Avec moins d'animations demandé au bureau, elle s'arrête net.
2. Dépose un fichier de Fichiers (Nautilus) dans le composeur : il est
   joint. Une image déposée est jointe elle aussi, pas placée dans le
   texte.
3. Sous Wayland, avec IBus (une saisie avec accents morts, ou une
   méthode d'entrée comme le pinyin) : les caractères composés arrivent
   dans le texte, l'objet et « À ».
4. Copie un passage mis en forme d'une page web ou de LibreOffice, colle
   dans un mail mis en forme : gras, liens et listes suivent ; dans un
   mail en texte brut, le texte seul.

## 9. Ce qui reste

Note ici ce qui ne va pas ; chaque point devient un ticket.
