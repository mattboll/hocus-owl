# Recette du Sprint 3 : la copie

Sur ta machine, dans ta session. Le compte de test d'abord, puis, quand
tu le décides, un vrai compte. Rien ne change sur Gmail : la copie ne
fait que lire (copy.md, section 3).

## 1. Construire

```sh
cd hocus-owl            # sur sprint/3
export CARGO_TARGET_DIR=~/github/hocus-owl-target
~/github/hocus-panda-tools/capped cargo build --release --locked -p owl-daemon -p owl-cli -p owl-extract
B=$CARGO_TARGET_DIR/release
```

Avant le premier essai, `~/.config/hocus-owl` et
`~/.local/share/hocus-owl` ne doivent pas exister (sinon, voir
section 7 pour les retirer).

## 2. Lancer le processus de fond

Dans un terminal à lui, au premier plan (son journal s'y affiche) :

```sh
$B/hocus-owl-daemon
```

Dans un autre terminal :

```sh
$B/hocus-owl status
```

Tu dois voir : `The background process runs, with no account yet.`

## 3. Ajouter le compte de test

Commande de développeur temporaire, retirée au Sprint 5 (remplacée par
« Ajouter un compte » de la fenêtre). Le compte doit être dans les
comptes en ligne de GNOME.

```sh
$B/hocus-owl dev add-account --name Essai --address <adresse du compte de test>
```

Elle se connecte, regarde la boîte et affiche les faits avant copie :
nombre de messages et taille, emplacement
(`~/.local/share/hocus-owl/essai`), durée estimée, espace disque libre,
`Gmail: nothing changes there; the copy only reads.` Puis
`Start the copy? [y/N]` : réponds `y`.

## 4. Suivre `status`

```sh
watch -n 1 $B/hocus-owl status
```

À chaque phase (sur le compte de test, elles passent vite) :

| Phase | Ce que tu lis |
|---|---|
| connexion | `Essai is connecting to its server.` |
| les en-têtes | `Essai, <adresse>: copying the headers, 1,200 of 3,050; 2.1 MB of today's 2 GB; … left.` |
| les 30 derniers jours | `… copying the last 30 days, 412 of 3,050; …` |
| le reste | `… copying the rest, newest first, …` |
| fini | `Essai is up to date: every message is here.` |

La deuxième ligne, `essai: N messages here, X on disk.`, grandit avec
la copie.

## 5. Pause et reprise

```sh
$B/hocus-owl copy pause essai
```

Attendu : `Essai's copy is paused: nothing more is fetched until you
resume it, even after a restart.`, et `status` dit `… copy is paused …`.
Envoie-toi un mail depuis le téléphone : en pause, il arrive quand même
en quelques secondes (`N messages here` augmente de 1), mais la copie
n'avance plus.

```sh
$B/hocus-owl copy resume essai
```

La copie reprend où elle en était, ou `up to date` si elle était finie.

## 6. Vérifier que rien n'a changé sur Gmail

```sh
$B/hocus-owl status --wire     # Refused: none. Seuls des verbes de lecture dans Sent.
$B/hocus-owl check essai       # essai: N messages, every file intact.
```

Dans la page web de Gmail du compte de test : les messages non lus le
sont toujours, les libellés sont les mêmes, rien n'a bougé de dossier.
(Repère un message non lu avant de commencer.)

## 7. Arrêter, et retirer la copie

Arrêter : `Ctrl+C` dans le terminal du processus de fond. Il finit ce
qu'il écrivait et s'arrête ; relancé, il reprend la copie où elle en
était, sans rien retélécharger.

La copie d'un compte vit dans `~/.local/share/hocus-owl/<id>/` (ici
`essai`), la configuration dans `~/.config/hocus-owl/config.toml`. Pour
retirer le compte de test, processus arrêté :

```sh
rm -r ~/.local/share/hocus-owl/essai
```

puis supprime son bloc `[[accounts]]` dans `~/.config/hocus-owl/config.toml`.
Pour tout retirer :

```sh
rm -r ~/.local/share/hocus-owl ~/.config/hocus-owl
```

## 8. Un vrai compte, quand tu le décides

Même chemin, sections 2 à 7, avec son nom et son adresse :

```sh
$B/hocus-owl dev add-account --name Perso --address <ton adresse>
```

Lis les faits avant de répondre : la copie est limitée à 2 Go par
24 heures glissantes, elle peut donc durer plusieurs jours. Réponds `N`
pour ne rien copier ; tu peux mettre en pause, arrêter le processus et
le relancer quand tu veux. Avec `--app-password` (au lieu des comptes
GNOME), le mot de passe est demandé sans écho et gardé dans le
trousseau (élément `hocus-owl: perso (app password)`, à supprimer dans
Seahorse si tu retires le compte).

## Les tests sur le compte de test

Ils exigent le libellé `hocus-owl-test-account` sur le compte de test (à
créer à la main dans la page web de Gmail, jamais par un test) ; sans
lui, ils refusent le compte. Environ une heure (un test garde une
session au-delà de l'expiration du jeton) :

```sh
OWL_TEST_GMAIL=<adresse du compte de test> ~/github/hocus-panda-tools/capped \
    cargo nextest run -p owl-sync --run-ignored only gmail::
```
