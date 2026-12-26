# FestiCam

FestiCam compose des modèles (caméras, images, vidéos, dossiers) sur une timeline et les diffuse en boucle sur un vidéoprojecteur branché en second écran.

## Télécharger

Chaque push sur GitHub fabrique les fichiers d'installation :

1. Ouvrir l'onglet [Actions](https://github.com/Oxilian37/FestiCam/actions/workflows/compilation.yml), connecté à GitHub.
2. Cliquer sur la dernière exécution verte.
3. En bas de la page, dans « Artifacts », prendre le fichier voulu :
   - Windows : `FestiCam-Installateur.exe`
   - Linux : `festicam_<version>_amd64.deb`

## Installer

**Windows.** Lancer `FestiCam-Installateur.exe`. Tout est inclus. L'installateur n'est pas signé : si Windows affiche « Windows a protégé votre ordinateur », cliquer sur « Informations complémentaires » puis « Exécuter quand même ».

**Linux.** Dans le dossier du téléchargement :

```bash
sudo apt install ./festicam_*_amd64.deb
```

FestiCam apparaît ensuite dans le menu des applications.

## Utiliser

1. Brancher le projecteur en écran étendu, pas en miroir.
2. Importer des images, vidéos ou dossiers, puis les glisser sur la timeline avec les caméras.
3. Régler la durée en tirant le bord d'un élément, et la transition en cliquant dessus.
4. Cliquer sur « Diffuser » et choisir l'écran. Échap arrête la diffusion.

« Passage manuel » donne la main pendant la diffusion : chaque touche choisie dans les Paramètres affiche sa source. FestiCam ne produit aucun son.

## Versions prises en charge

| Système | Versions |
| --- | --- |
| Windows | 10 et 11, 64 bits |
| Ubuntu | 22.04, 24.04, 26.04, 64 bits (amd64) |
| Debian | 12, 13, 64 bits (amd64) |
| Linux Mint | 21.3, 22, 64 bits (amd64) |
| macOS | le code compile, aucun fichier n'est fourni |

## Lancer depuis le code

Il faut [Rust](https://rustup.rs) et FFmpeg dans le PATH.

```bash
cargo run --release
cargo test --release
```

Pour essayer sans webcam, indiquer un fichier de caméras simulées, une par ligne, au format `sim:<numéro>|<nom>|<source lavfi de FFmpeg>` :

```bash
echo 'sim:1|Caméra de test|testsrc=s=1280x720:r=25' > cameras.txt
FESTICAM_CAMERAS_SIMULEES=cameras.txt cargo run --release
```
