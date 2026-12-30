# FestiCam

FestiCam compose des modèles (caméras, images, vidéos, dossiers) sur une timeline et les diffuse en boucle sur un vidéoprojecteur branché en second écran.

## Télécharger

Les fichiers d'installation sont dans les [publications GitHub](https://github.com/Oxilian37/FestiCam/releases) :

- Windows : `FestiCam-Installateur.exe`
- Linux : `festicam_<version>_amd64.deb`
- Android : `FestiCam-Camera.apk`

Une publication est créée automatiquement quand le numéro de version de `Cargo.toml` change sur `main`.

## Installer

**Windows.** Lancer `FestiCam-Installateur.exe`. Tout est inclus, y compris ce qu'il faut pour un téléphone branché en USB. L'installateur n'est pas signé : si Windows affiche « Windows a protégé votre ordinateur », cliquer sur « Informations complémentaires » puis « Exécuter quand même ».

**Linux.** Dans le dossier du téléchargement :

```bash
sudo apt install ./festicam_*_amd64.deb
```

FestiCam apparaît ensuite dans le menu des applications.

**Android.** Télécharger `FestiCam-Camera.apk`, puis suivre [android/GUIDE.md](android/GUIDE.md).

## Utiliser

1. Brancher le projecteur en écran étendu, pas en miroir.
2. Dans chaque catégorie, la tuile « + » ajoute une caméra trouvée, ou importe des images, des vidéos ou des dossiers. Glisser ensuite une vignette sur la timeline.
3. « Webcam téléphone » relie un téléphone Android, règle l'objectif, la qualité, la rotation et le miroir, et permet de mettre à jour FestiCam Caméra. Quand un téléphone branché a besoin d’une version plus récente, le bandeau affiche « Faut le faire !!! ». L’installation sur le téléphone n’est pas automatique. Ces réglages sont retenus et redonnés au téléphone quand il revient.
4. Régler la durée en tirant le bord d'un élément, et la transition en cliquant dessus. Un double-clic ouvre les réglages. Suppr demande confirmation. Ctrl+Z annule, Ctrl+Y rétablit.
5. Dans un dossier, chaque média peut être désactivé, avoir sa durée, et une vidéo peut être lue en entier ou reprise où elle s'était arrêtée.
6. Cliquer sur « Diffuser » et choisir l'écran. Échap arrête la diffusion. Un clic hors d'une fenêtre de réglage la ferme.

Au démarrage, si une publication GitHub plus récente existe, FestiCam la télécharge, l’installe et redémarre tout seul. Le bouton « Mise à jour » reste disponible pour une vérification manuelle.

« Sauvegarder » demande le nom du modèle, puis le range dans le dossier de FestiCam. « Ouvrir » montre la liste des modèles déjà rangés là.

« Passage manuel » donne la main pendant la diffusion : chaque touche choisie dans les Paramètres affiche sa source. FestiCam ne produit aucun son.

## Versions prises en charge

| Système | Versions |
| --- | --- |
| Windows | 10 et 11, 64 bits |
| Ubuntu | 22.04, 24.04, 26.04, 64 bits (amd64) |
| Debian | 12, 13, 64 bits (amd64) |
| Linux Mint | 21.3, 22, 64 bits (amd64) |

## Lancer depuis le code

Il faut [Rust](https://rustup.rs), FFmpeg dans le PATH, et un compilateur C++. Pour un téléphone, il faut aussi `adb`.

```bash
cargo run --release
cargo test --release
```

Pour essayer sans webcam, indiquer un fichier de caméras simulées, une par ligne, au format `sim:<numéro>|<nom>|<source lavfi de FFmpeg>` :

```bash
echo 'sim:1|Caméra de test|testsrc=s=1280x720:r=25' > cameras.txt
FESTICAM_CAMERAS_SIMULEES=cameras.txt cargo run --release
```
