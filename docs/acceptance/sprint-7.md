# Recette du Sprint 7 : écrire et envoyer

Sur ta machine, dans ta session. Le compte de test d'abord, puis un vrai
compte (writing.md, section 15). Ce sprint est coupé au minimum pour
écrire tous les jours (sprint-7-tickets.md, « The MVP cut ») : écrire,
répondre, répondre à tous, transférer, joindre des fichiers, envoyer
depuis Gmail avec 10 secondes pour annuler. Les brouillons restent sur
cet ordinateur. Après ce sprint, le projet fait une pause : ce fichier
est aussi ton mode d'emploi pendant la pause.

## 0. Les captures, d'abord

Clair et sombre, français et anglais, à comparer à la maquette (vue « Au
Sprint 7 ») :

| Quoi | Où |
|---|---|
| La fenêtre d'écriture : nouveau message, réponse à tous, adresse incomplète | `~/github/hocus-owl-s2b/target/shots/composer-*` |
| Brouillons, Boîte d'envoi, « Ta réponse » dans le lecteur, la barre d'envoi dans chaque état | `~/github/hocus-owl-s2b/target/shots/115/` |

## 1. Construire et lancer (aussi pendant la pause)

Toujours depuis `main`, en version optimisée :

```sh
cd ~/github/hocus-owl
git switch main && git pull
export CARGO_TARGET_DIR=~/github/hocus-owl-target
~/github/hocus-panda-tools/capped cargo build --release --locked -p owl-daemon -p owl-cli -p owl-extract -p owl-reader -p owl-window
B=$CARGO_TARGET_DIR/release
```

Si un processus de fond plus ancien tourne, arrête-le d'abord : ferme la
fenêtre, `pidof hocus-owl-daemon` donne son PID, puis `kill <son PID>`
(il finit les gestes en cours avant de s'arrêter). Puis `$B/hocus-owl`,
qui ouvre la fenêtre et démarre le processus de fond.

**Une fois lancé, pas de retour arrière** : au premier démarrage, la copie
de chaque compte passe au schéma 0009 (brouillons et boîte d'envoi). Une
version plus ancienne de hocus-owl ne peut plus l'ouvrir ensuite. Pour
mettre à jour pendant la pause : `git pull`, la même commande de
construction, arrêter l'ancien processus de fond par son PID, relancer.

## 2. Ce qui a été vérifié sans toi

Sur le compte de test, par les tests `gmail::` (lancés exprès, une fois),
par le vrai chemin du produit jusqu'à `smtp.gmail.com`, chaque message
envoyé **à l'adresse du compte de test elle-même et à aucune autre** (le
banc refuse tout autre destinataire avant d'écrire quoi que ce soit) :

- un message part au bout des 10 secondes, une seule fois ; Gmail en
  garde **une seule copie**, à la fois dans la boîte et dans Envoyés, avec
  notre Message-ID ; elle est visible par IMAP environ 1,4 s après
  l'accord de Gmail ;
- sa réponse rejoint la même conversation dans Gmail ;
- un message dont le seul destinataire est en Cci : la copie que Gmail
  range dans Envoyés porte un champ `Bcc` (Cci) qui le nomme (Gmail
  l'ajoute lui-même ; ce que reçoivent les destinataires n'en a pas) ;
- l'envoi coupé juste après le point final, Gmail l'ayant reçu : le
  message est donné « incertain », retrouvé dans Envoyés, marqué envoyé,
  et **jamais renvoyé** ;
- les limites que Gmail annonce : 35 882 577 octets par message en SMTP
  (hocus-owl s'arrête à 25 Mo, celle de Gmail pour les pièces jointes) ;
- aucune commande `EXPUNGE` ni `CLOSE`, rien de refusé.

Ces tests ont laissé dans la boîte du compte de test quelques mails
« hocus-owl test … » envoyés à lui-même : tu peux les ignorer ou les
supprimer.

## 3. Le compte de test : écrire

Fenêtre ouverte sur `Essai`, l'onglet Gmail du compte de test ouvert à
côté, et ton téléphone. Chaque message va **à l'adresse du compte de test
elle-même**. Après chaque envoi, regarde Gmail (boîte et Envoyés) et le
téléphone.

1. **Nouveau message** (`c`) : à toi-même, un objet, deux lignes.
   Envoyer (`Ctrl ↵`). Attendu : la barre au pied de la fenêtre « Part
   dans 10 s », puis « Envoi en cours… », puis « Envoyé à <heure> » ; le
   mail arrive une fois dans la boîte de Gmail et dans Envoyés.
2. **Répondre** (`r`) à ce mail. Attendu : « Re: <objet> », la citation
   sous ton texte ; dans Gmail, la réponse dans la même conversation, la
   citation repliée comme celles de Gmail.
3. **À tous** (`a`) sur une conversation où le compte de test est en
   copie avec d'autres : vérifie que les destinataires proposés sont
   ceux attendus, puis **remplace-les tous par l'adresse du compte de
   test** avant d'envoyer.
4. **Transférer** (`f`) un mail qui porte un PDF, à toi-même. Attendu :
   le PDF suit, l'en-tête « ---------- Message transféré --------- » ;
   dans Gmail, le PDF s'ouvre. Puis un nouveau message avec **Joindre**,
   un PDF de ton disque : il part aussi.
5. **Annuler dans les 10 secondes** : envoie, puis « Annuler » sur la
   barre (ou `z`). Attendu : rien n'arrive dans Gmail ; le message revient
   dans Brouillons, à rouvrir.
6. **Fermer puis rouvrir** : commence une réponse, Fermer. Attendu : la
   conversation montre « brouillon en cours », Brouillons le liste ; le
   rouvrir rend ton texte. **Supprimer** dans la fenêtre d'écriture : le
   toast « Brouillon supprimé » et son Annuler le rendent.
7. **Couper le réseau pendant un envoi** :
   - coupe le réseau, puis envoie. Attendu : « En attente d'envoi : pas
     de réseau » ; rebranche : il part, une fois ;
   - envoie un message avec une grosse pièce jointe (quelques Mo) et coupe
     le réseau pendant « Envoi en cours… ». Attendu, selon le moment : il
     attend et repart au retour du réseau, ou « Envoi incertain :
     vérification dans Envoyés… » puis « Envoyé à <heure> » s'il était
     arrivé. Dans Gmail : **jamais deux fois**. S'il dit « Pas trouvé dans
     Envoyés », c'est toi qui choisis : Renvoyer, ou Garder en brouillon.
8. **Ce que Gmail a reçu** : `$B/hocus-owl status --wire`. Attendu, à côté
   des lectures : `SMTP EHLO`, `SMTP AUTH`, `SMTP MAIL`, `SMTP RCPT`,
   `SMTP DATA`, `SMTP MESSAGE`, `SMTP QUIT` ; jamais `EXPUNGE` ni `CLOSE`,
   rien de refusé.

## 4. Un vrai compte

Un premier mail **à toi-même**, depuis ton vrai compte : Nouveau message,
ton adresse, Envoyer. Regarde Gmail et le téléphone : une fois dans la
boîte, une fois dans Envoyés, ton adresse en expéditeur. Puis une réponse
à toi-même. Ensuite, quand tu le décides : à d'autres personnes, de ta
main.

## 5. Limites connues

- **Brouillons sur cet ordinateur seulement** : ils ne vont pas dans les
  Brouillons de Gmail, ni sur le téléphone ; un brouillon commencé ici se
  finit ici.
- **Pas de signature.**
- **Ton adresse seule comme expéditeur** : pas de nom affiché avant elle,
  pas d'alias Gmail.
- **Pas de suggestion de destinataires** : tape l'adresse entière.
- **Pas de liens `mailto:`** : hocus-owl n'est pas l'application de mail
  du bureau.
- **Gmail seulement** : un compte qui n'est pas Gmail ne peut pas
  envoyer.
- Pas de vérification « pièce jointe oubliée », pas de fichier glissé dans
  la fenêtre d'écriture : passe par Joindre.
- Les agents (MCP) lisent et rangent ; ils n'écrivent pas de brouillons et
  n'envoient jamais.

## 6. Revenir en arrière

Un message parti ne se rappelle pas : les 10 secondes de la barre sont le
seul Annuler. Pour tout arrêter : ferme la fenêtre, puis
`kill <PID de hocus-owl-daemon>` ; un envoi coupé ainsi est vérifié dans
Envoyés au démarrage suivant, jamais renvoyé sans toi.
