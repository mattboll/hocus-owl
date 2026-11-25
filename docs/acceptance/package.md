# Recette du paquet et de la mise à jour (#137, #138)

Sur ta machine, dans ta session (daily-use.md, sections 2 et 3). Le
paquet ne touche ni ta configuration, ni tes copies, ni le trousseau :
seul le processus de fond les écrit, comme avant.

## 1. Construire le paquet

```sh
cd hocus-owl            # sur la branche du lot
set -o pipefail
CARGO_TARGET_DIR=~/github/hocus-owl-target ~/github/hocus-panda-tools/capped packaging/deb/build.sh
```

Il affiche le chemin du `.deb` (sous `$CARGO_TARGET_DIR/packages/`) et a
déjà vérifié ses fichiers et la version de chaque programme. lintian
n'est pas installé : le script le dit ; une fois installé
(`apt install lintian`), relance `packaging/deb/check.sh LE.deb`.

## 2. La première installation

Le processus de fond que tu lances à la main depuis
`~/github/hocus-owl-target/release/` tient le verrou : installer le paquet
ne le change pas.

1. Note son PID (`hocus-owl status`, ou `cat ~/.local/share/hocus-owl/daemon.lock`).
2. Avant, pour comparer : `hocus-owl check` et la liste des éléments du
   trousseau (Seahorse, « hocus-owl »).
3. `sudo dpkg -i LE.deb`.
4. Arrête l'ancien par son PID (`kill <PID>`), ou redémarre la session.
5. Rouvre la session (ou lance « hocus-owl » depuis le lanceur) : la
   chouette est dans la barre sans ouvrir la fenêtre ;
   `hocus-owl status` commence par « Background process 0.1.0+…, PID …,
   /usr/libexec/hocus-owl/hocus-owl-daemon, systemd service » ;
   `journalctl --user -u hocus-owl` montre ses lignes.
6. La secrétaire : relance une fois
   `claude mcp add hocus-owl --scope project -- /usr/bin/hocus-owl mcp --agent secretary`
   dans son dossier.

## 3. Une mise à jour

Reconstruis un paquet (étape 1 : chaque construction est une version
plus récente). Avant de l'installer : un envoi tenu (Envoyer, puis
l'installation dans les 10 s), un geste hors ligne (Wi-Fi coupé, un
mail rangé), le compositeur ouvert sur un brouillon.

`sudo dpkg -i LE-NOUVEAU.deb`, puis, en quelques secondes :

- `hocus-owl status` dit la nouvelle version (pendant l'attente :
  « Restarting into … ») ;
- la fenêtre revient seule sur le même compte, la même liste, avec son
  brouillon ;
- le Wi-Fi rallumé : l'envoi part une fois, le geste est sur Gmail ;
- les notifications ouvertes sont restées.

## 4. Retirer, purger

`sudo dpkg -r hocus-owl`, puis `sudo dpkg -P hocus-owl` : le processus
de fond s'arrête (son programme a disparu). Relance celui du dépôt
(`~/github/hocus-owl-target/release/hocus-owl`) : `hocus-owl check` et
le trousseau sont les mêmes qu'à l'étape 2.2.

## 5. Ce que seule ton installation peut vérifier

- Les bibliothèques que la fenêtre ouvre au démarrage (Wayland,
  xkbcommon, Vulkan, EGL) : le paquet les demande, aucun conteneur ne l'a
  essayé.
- Le lanceur de Hocuspanda et son icône, l'entrée de démarrage avec la
  session, l'unité systemd réelle (`systemctl --user status hocus-owl`).
