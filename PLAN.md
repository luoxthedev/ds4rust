# DS4Rust — Plan

Objectif : une appli Windows en Rust, très légère, pour utiliser une manette PS5 (DualSense, DualSense Edge) dans les jeux, avec les fonctions de DS4Windows.

## v0.1 (fait, 17/12/2026)
Connexion USB et Bluetooth, manette Xbox 360 virtuelle (ViGEmBus), masquage de la vraie manette (HidHide), batterie, réduction dans la zone de notification. Testé sur le PC : connexion, batterie et HidHide OK ; erreur 259 de la manette virtuelle corrigée en 0.1.1.

## v0.2 — toutes les fonctions de DS4Windows + nouvelle interface (publiée le 18/12/2026)

### A. Nouvelle interface
- Interface Slint (rendu logiciel, pas de carte graphique sollicitée), thème clair / sombre comme Windows 11.
- Pages : **Manettes**, **Profils**, **Profils auto**, **Réglages**, **Journal**, **À propos**.
- Page Manettes : une carte par manette (modèle, USB / Bluetooth, batterie, latence, sortie, profil, bouton Déconnecter en Bluetooth) et un test des entrées en direct (sticks, gâchettes, boutons, pavé tactile, gyroscope).
- Icône du tray : batterie dessinée, menu (ouvrir, masquage, quitter), bulles de notification.
- La fenêtre est libérée de la mémoire quand elle est fermée (l'appli reste dans le tray).

### B. Profils (un fichier par profil dans `%APPDATA%\DS4Rust\profiles`)
- Créer, dupliquer, renommer, supprimer ; un profil par emplacement de manette ; changements appliqués tout de suite.
- Sortie : manette Xbox 360, DualShock 4 (avec gyroscope et pavé tactile transmis au jeu) ou aucune (clavier / souris seulement).
- Boutons : chaque bouton (y compris croix directionnelle, pavé tactile, Mute, palettes de la Edge) vers un bouton de manette, une touche du clavier, un bouton ou la molette de la souris, une action spéciale ; tir automatique (turbo).
- Sticks : zone morte, anti zone morte, zone max, sensibilité, courbes (linéaire, précision améliorée, quadratique, cubique, sorties douces), inversion des axes, stick en souris.
- Gâchettes : zone morte, anti zone morte, zone max, sensibilité, courbe ; gâchettes adaptatives (résistance, clic d'arme, vibration).
- Lumières : barre lumineuse (couleur fixe, selon la batterie, arc-en-ciel, éteinte, couleur choisie par le jeu en sortie DS4, clignote si batterie faible), luminosité, LED joueur, LED du micro.
- Vibrations : transmises du jeu à la manette, puissance réglable, bouton de test.
- Pavé tactile : souris (déplacement, toucher pour cliquer, défilement à deux doigts, clic gauche / droit selon la zone).
- Gyroscope : souris ou stick, activation permanente / en maintenant un bouton / en basculant, sensibilité, inversion, lissage, recalibrage.
- Actions spéciales : profil suivant / précédent, déconnecter la manette Bluetooth, activer / couper le gyroscope.

### C. Réglages généraux
- Démarrer avec Windows, démarrer dans le tray, notifications (connexion, batterie faible).
- Masquage HidHide (déjà fait), déconnexion Bluetooth après inactivité.
- Profils auto : un profil selon le programme au premier plan.
- Serveur UDP (DSU / Cemuhook) pour le gyroscope dans les émulateurs (Cemu, Yuzu, Dolphin…).
- Jusqu'à 4 manettes en même temps, chacune avec sa manette virtuelle et son profil.

### D. Finition
- Build release (un seul `.exe`), tests des fonctions pures (`cargo test`), captures de l'interface.
- À tester sur le PC : chaque page, Xbox et DS4, vibrations, lumières, gyroscope, pavé tactile, Bluetooth.

## Plus tard
Choix du profil depuis le menu du tray, macros enregistrées, gâchettes en deux temps, gestes du pavé tactile, installateur, mise à jour automatique.
