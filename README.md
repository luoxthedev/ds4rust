# DS4Rust

[![CI](https://github.com/luoxthedev/ds4rust/actions/workflows/ci.yml/badge.svg)](https://github.com/luoxthedev/ds4rust/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/luoxthedev/ds4rust)](https://github.com/luoxthedev/ds4rust/releases/latest)
[![Licence MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

DS4Rust permet d'utiliser une manette PS5 (DualSense ou DualSense Edge) dans les jeux PC, à la
manière de DS4Windows, mais en Rust et en consommant le moins possible : un seul `.exe`, pas de
.NET, rendu de l'interface sans carte graphique, et aucune boucle active (le programme attend les
rapports de la manette au lieu de les surveiller). Fermée, la fenêtre est détruite pour rendre sa
mémoire : il ne reste que l'icône de la zone de notification.

## Télécharger

Prends `ds4rust.exe` dans la [dernière release](https://github.com/luoxthedev/ds4rust/releases/latest)
(Windows 10 ou 11, 64 bits). Il n'y a rien à installer à part les pilotes ci-dessous.
À partir de la 1.3, DS4Rust se met ensuite à jour tout seul.

## Ce que fait DS4Rust

- **Manettes** : jusqu'à 4 DualSense en USB ou Bluetooth, détectées dès qu'on les branche ou les
  allume. Pour chacune : batterie, latence, manette virtuelle, profil, test des vibrations,
  recalibrage du gyroscope, déconnexion Bluetooth, et une page « entrées en direct » (sticks,
  gâchettes, boutons, pavé tactile, gyroscope, sortie envoyée au jeu, écart des sticks au centre)
  avec un **mode testeur** : tant qu'il est actif, les jeux ne reçoivent rien de la manette.
- **Manette virtuelle** (ViGEmBus) : Xbox 360, DualShock 4 (le gyroscope et le pavé tactile sont
  transmis au jeu) ou aucune (clavier et souris seulement). Les vibrations du jeu reviennent à la
  DualSense, avec une puissance réglable.
- **Profils** (un fichier `.ini` par profil, import / export) :
  - chaque bouton (croix, pavé tactile, Mute, palettes de la Edge compris) vers un bouton de
    manette, une touche du clavier, un bouton ou la molette de la souris, une action spéciale
    (profil suivant / précédent, déconnecter, gyroscope ou pavé tactile on / off) ou la macro,
    avec turbo ;
  - **macro** (onglet Macro, sur le bouton micro par défaut) : suite d'appuis de boutons de
    manette, de touches ou de la souris, avec maintien, pause et étapes simultanées ; jouée une
    fois, en boucle tant qu'on maintient, ou en interrupteur ;
  - sticks : zone morte, anti zone morte, zone max, sensibilité, 6 courbes, inversion, sortie vers
    l'autre stick, la souris, les touches ou la croix ;
  - gâchettes : mêmes réglages, plus les gâchettes adaptatives (résistance, clic d'arme, vibration) ;
  - lumière : couleur fixe, selon la batterie, arc-en-ciel, respiration, dégradé entre deux
    couleurs, stroboscope ou éteinte, luminosité, clignotement batterie faible, couleur du jeu
    (sortie DS4), LED joueur et LED du micro ; ambiances prêtes à l'emploi (Néon, Feu, Océan,
    Police…) et ambiances personnelles enregistrables ;
  - pavé tactile en souris (toucher pour cliquer, clic gauche / droit selon le côté, défilement à
    deux doigts) ;
  - gyroscope en souris ou en stick : toujours, en maintenant ou en basculant un bouton,
    sensibilité, inversion, axe horizontal, lissage, zone morte.
- **Profils automatiques** : un profil selon le jeu ou le programme au premier plan.
- **Réglages** : démarrer avec Windows, démarrer dans la zone de notification, notifications
  (connexion, batterie faible), seuil de batterie faible, cacher la vraie manette aux jeux
  (HidHide), déconnexion Bluetooth après inactivité, serveur DSU / Cemuhook pour le gyroscope
  dans les émulateurs (Cemu, Yuzu, Ryujinx, Dolphin…), thème clair / sombre / comme Windows.
- **Zone de notification** : icône de batterie dessinée, info-bulle, menu (ouvrir, cacher la
  manette, quitter).
- **Mises à jour automatiques** : DS4Rust regarde la dernière version publiée ici au lancement
  puis toutes les 6 h, télécharge `ds4rust.exe`, vérifie son empreinte SHA-256 et le remplace
  quand tu quittes l'application (ou tout de suite avec « Redémarrer maintenant »). Désactivable
  dans Réglages.

## Avant de commencer

1. **ViGEmBus** (obligatoire) : le pilote qui crée la manette virtuelle. Il est sans doute déjà
   installé si tu utilises DS4Windows. Sinon : <https://github.com/nefarius/ViGEmBus/releases>
2. **HidHide** (recommandé) : il cache la vraie manette aux jeux. Sans lui, certains jeux voient
   deux manettes. <https://github.com/nefarius/HidHide/releases>
3. **Ferme DS4Windows** avant de lancer DS4Rust : les deux en même temps créent deux manettes
   virtuelles. DS4Rust affiche un avertissement s'il le voit ouvert.

## Utilisation

Lance `ds4rust.exe`, puis branche la manette en USB ou allume-la en Bluetooth (elle doit déjà être
appairée dans Paramètres Windows > Bluetooth).

| Option | Effet |
| --- | --- |
| `ds4rust.exe --tray` | démarre directement dans la zone de notification |
| `ds4rust.exe --debug` | ouvre une console qui affiche le journal en direct |

Correspondance par défaut (sortie Xbox 360) :

| DualSense | Xbox 360 |
| --- | --- |
| Croix / Rond / Carré / Triangle | A / B / X / Y |
| L1 / R1 | LB / RB |
| L2 / R2 (analogiques) | gâchettes gauche / droite |
| L3 / R3 | clic stick gauche / droit |
| Create / Options | Back / Start |
| Bouton PS | Guide |
| Croix directionnelle, sticks | identiques |
| Pavé tactile (clic) | Back |

## Fichiers créés

- Réglages et profils : `%APPDATA%\DS4Rust\` (`settings.ini`, dossier `profiles`).
- Journal : `ds4rust.log` (connexions, erreurs, jamais les entrées), visible aussi dans la page
  Journal.
- Pendant une mise à jour, à côté de l'exécutable : `ds4rust.exe.update` (nouvelle version
  vérifiée) puis `ds4rust.exe.old` (ancienne version, supprimée au lancement suivant).

## En cas de problème

- **« ViGEmBus introuvable »** : installe ViGEmBus (lien plus haut) puis relance DS4Rust.
- **Doubles entrées** : vérifie que DS4Windows est fermé. Si le jeu passe par Steam, Steam Input
  peut aussi prendre la manette : désactive « Prise en charge des manettes PlayStation » dans
  Steam (Paramètres > Manette), ou laisse HidHide masquer la manette.
- **« Impossible de l'ouvrir »** : ferme HidHide Configuration Client s'il est ouvert, puis
  rebranche la manette.
- Pour tout autre souci : envoie le contenu de la page Journal (ou le fichier `ds4rust.log`).

## Compiler soi-même

1. Installe Rust : <https://rustup.rs> (chaîne MSVC, avec les « Outils de génération Visual Studio »).
2. Dans ce dossier : `cargo build --release`. L'exécutable est dans `target\release\ds4rust.exe`.
3. `cargo test` lance les tests (décodage de la manette, profils, réglages, conversions, DSU).

## Publier une version

Mets à jour `version` dans `Cargo.toml`, ajoute la section correspondante dans `CHANGELOG.md`,
puis pousse sur `main` : le workflow « Release » voit la nouvelle version, compile `ds4rust.exe`
sur Windows, crée le tag `vX.Y.Z` et publie la release (exe, zip et sommes SHA-256, avec les
notes du CHANGELOG). Pousser un tag `vX.Y.Z` à la main marche aussi.

Chaque push sur `main` et chaque pull request passent par la CI : formatage, clippy, tests et
build Windows (l'exe compilé est disponible dans les artefacts du workflow).

L'interface est écrite en [Slint](https://slint.dev) (dossier `ui/`), sous sa licence libre de
redevances, qui demande d'afficher « Made with Slint » : c'est fait dans la page À propos.

## Organisation du code

| Fichier | Rôle |
| --- | --- |
| `src/dualsense.rs` | protocole de la DualSense : rapports USB et Bluetooth, calibration, sorties |
| `src/profile.rs`, `src/config.rs` | profils, réglages et bibliothèque de profils |
| `src/mapping.rs` | conversion des entrées selon le profil (boutons, sticks, gyro, pavé tactile) |
| `src/lights.rs`, `src/dsu.rs` | lumières, serveur DSU pour les émulateurs |
| `src/engine.rs`, `src/controller.rs` | moteur : détection, un fil par manette, profils auto |
| `src/vigem.rs`, `src/input_sim.rs`, `src/hidhide.rs` | manette virtuelle, clavier / souris, HidHide |
| `src/gui.rs`, `src/tray.rs`, `ui/*.slint` | interface et zone de notification |
| `src/update.rs` | mises à jour automatiques (WinHTTP, SHA-256, remplacement de l'exécutable) |
| `src/icon.rs`, `src/log.rs`, `src/util.rs`, `src/paths.rs`, `src/keys.rs` | icônes, journal, utilitaires |
| `res/` | icône, illustration de la manette, manifeste Windows et informations de version |

## Licence

DS4Rust est sous licence [MIT](LICENSE). C'est une réécriture indépendante : aucun code de
DS4Windows n'est repris. Pilotes utilisés : [ViGEmBus](https://github.com/nefarius/ViGEmBus) et
[HidHide](https://github.com/nefarius/HidHide) de Nefarius. DualSense et PlayStation sont des
marques de Sony Interactive Entertainment ; ce projet n'est pas affilié à Sony.
