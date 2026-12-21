# Journal des versions

Le format suit [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/) et les numéros de
version suivent [SemVer](https://semver.org/lang/fr/).

## [1.4.0] - 2026-12-21

### Ajouté
- Mode testeur (page « Entrées en direct ») : la manette n'envoie plus rien aux jeux, ni au
  clavier ou à la souris ; boutons, sticks, gâchettes, pavé et gyroscope s'affichent seulement
  dans l'app. Il se coupe tout seul en quittant la page. Affiche aussi l'écart des sticks au
  centre pour repérer une dérive.
- Macros : nouvel onglet « Macro » dans chaque profil. Une suite d'appuis (boutons de manette,
  touches du clavier, souris) avec durée de maintien, pause et étapes simultanées, jouée une fois,
  en boucle tant qu'on maintient, ou en interrupteur. Le bouton micro la déclenche par défaut, et
  n'importe quel bouton peut être réglé sur « Macro » dans l'onglet Boutons.

## [1.3.0] - 2026-12-21

### Ajouté
- Mises à jour automatiques : DS4Rust cherche une nouvelle version au lancement puis toutes les
  6 h, la télécharge depuis GitHub, vérifie son empreinte SHA-256 et l'installe quand tu le
  quittes. Bouton « Redémarrer maintenant » pour l'installer tout de suite, réglage pour
  désactiver, bouton « Rechercher » dans Réglages.

### Modifié
- La manette affichée reprend fidèlement la vraie DualSense : silhouette, partie noire centrale,
  pavé tactile, barres lumineuses le long du pavé, croix, touches, sticks et boutons. Toujours un
  dessin vectoriel, sans photo ni logo.

## [1.2.0] - 2026-12-21

### Modifié
- Nouvelle illustration de la DualSense, bien plus réaliste : coque avec reliefs et ombres, pavé
  tactile, croix directionnelle, touches d'action, sticks et boutons détaillés. La barre lumineuse
  reste dessinée dans la vraie couleur de la manette. Dessin vectoriel (`res/dualsense.svg`).
- Passage en version 1.2.

## [0.2.2] - 2026-12-21

### Ajouté
- Ambiances lumineuses : 12 presets prêts à l'emploi (Néon, Feu, Océan, Police…) dans l'onglet
  Lumière, et possibilité d'enregistrer ses propres ambiances.
- Nouveaux effets de barre lumineuse : respiration, dégradé entre deux couleurs, stroboscope.

### Corrigé
- Une erreur de lecture passagère (fréquente en Bluetooth) ne déconnecte plus la manette :
  DS4Rust réessaie pendant 2 s avant de la considérer comme débranchée, et le note dans le journal.

## [0.2.1] - 2026-12-18

### Modifié
- Mise à jour de `windows-sys` (0.61 vers 0.101).

## [0.2.0] - 2026-12-18

### Ajouté
- Toutes les fonctions de DS4Windows pour la DualSense et la DualSense Edge :
  - jusqu'à 4 manettes en même temps, chacune avec son profil ;
  - manette virtuelle Xbox 360, DualShock 4 (gyroscope et pavé tactile transmis au jeu) ou aucune ;
  - profils : remappage de chaque bouton (manette, clavier, souris, actions spéciales), turbo ;
  - sticks et gâchettes : zone morte, anti zone morte, zone max, sensibilité, 6 courbes, inversion,
    stick vers la souris, les touches ou la croix ;
  - gâchettes adaptatives (résistance, clic d'arme, vibration) ;
  - lumière (fixe, batterie, arc-en-ciel, couleur du jeu), LED joueur et micro ;
  - vibrations avec puissance réglable et bouton de test ;
  - pavé tactile en souris, gyroscope en souris ou en stick, recalibrage ;
  - profils automatiques selon le programme au premier plan ;
  - serveur DSU / Cemuhook pour le gyroscope dans les émulateurs ;
  - déconnexion Bluetooth (bouton, action spéciale ou après inactivité) ;
  - démarrer avec Windows, notifications, thème clair / sombre.
- Nouvelle interface (Slint) : pages Manettes, entrées en direct, Profils, Profils auto,
  Réglages, Journal et À propos.
- Client ViGEmBus intégré (plus de dépendance à `vigem-client`).

## 0.1.1 - 2026-12-17

### Corrigé
- « win error 259 » : la manette virtuelle n'est plus perdue quand ViGEmBus n'a pas encore de
  requête en attente.

## 0.1.0 - 2026-12-17

### Ajouté
- Connexion de la DualSense en USB et en Bluetooth, manette Xbox 360 virtuelle (ViGEmBus).
- Batterie dans la fenêtre et dans l'icône de la zone de notification.
- Masquage de la vraie manette avec HidHide.
- Réduction dans la zone de notification.

[1.4.0]: https://github.com/luoxthedev/ds4rust/releases/tag/v1.4.0
[1.3.0]: https://github.com/luoxthedev/ds4rust/releases/tag/v1.3.0
[1.2.0]: https://github.com/luoxthedev/ds4rust/releases/tag/v1.2.0
[0.2.2]: https://github.com/luoxthedev/ds4rust/releases/tag/v0.2.2
[0.2.1]: https://github.com/luoxthedev/ds4rust/releases/tag/v0.2.1
[0.2.0]: https://github.com/luoxthedev/ds4rust/releases/tag/v0.2.0
