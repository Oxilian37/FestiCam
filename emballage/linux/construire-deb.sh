#!/usr/bin/env bash
# Construit dist/festicam_<version>_amd64.deb à partir de target/release/festicam.
set -euo pipefail
cd "$(dirname "$0")/../.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
architecture=$(dpkg --print-architecture)
racine=$(mktemp -d)
trap 'rm -rf "$racine"' EXIT
paquet="$racine/festicam"

install -Dm755 target/release/festicam "$paquet/usr/bin/festicam"
# La bibliothèque cherche l'APK à côté du programme.
apk=${APK:-dist/FestiCam-Camera.apk}
[ -f "$apk" ] || { echo "APK introuvable : $apk"; exit 1; }
install -Dm644 "$apk" "$paquet/usr/bin/FestiCam-Camera.apk"
install -Dm644 emballage/linux/festicam.desktop "$paquet/usr/share/applications/festicam.desktop"
install -Dm644 assets/icones/festicam.svg "$paquet/usr/share/icons/hicolor/scalable/apps/festicam.svg"
install -Dm644 assets/icones/festicam.png "$paquet/usr/share/icons/hicolor/256x256/apps/festicam.png"
install -Dm644 assets/polices/LICENCE-Inter.txt "$paquet/usr/share/doc/festicam/LICENCE-Inter.txt"
install -Dm644 emballage/linux/copyright "$paquet/usr/share/doc/festicam/copyright"

# Bibliothèques liées au programme, avec la version minimale fournie par dpkg-shlibdeps.
mkdir -p "$racine/travail/debian"
printf 'Source: festicam\n\nPackage: festicam\nArchitecture: any\n' > "$racine/travail/debian/control"
liees=$(cd "$racine/travail" && dpkg-shlibdeps -O "$paquet/usr/bin/festicam" 2>/dev/null \
  | sed -n 's/^shlibs:Depends=//p')
# Bibliothèques chargées à l'exécution, invisibles pour dpkg-shlibdeps.
chargees="ffmpeg, libvulkan1, libegl1, libgl1-mesa-dri, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxrandr2, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-cursor0, libwayland-egl1"
# Fenêtres « Ouvrir » et « Enregistrer » : celles du bureau, ou zenity s'il n'en propose pas.
chargees="$chargees, zenity | xdg-desktop-portal-backend"
# Sans ces règles, un utilisateur ordinaire n'a pas accès au téléphone.
chargees="$chargees, adb, android-sdk-platform-tools-common"

mkdir -p "$paquet/DEBIAN" dist
cat > "$paquet/DEBIAN/control" <<CONTROLE
Package: festicam
Version: $version
Section: video
Priority: optional
Architecture: $architecture
Installed-Size: $(du -sk "$paquet/usr" | cut -f1)
Depends: $liees, $chargees
Recommends: mesa-vulkan-drivers
Maintainer: Jautrou Lilian <Oxilian37@users.noreply.github.com>
Homepage: https://github.com/Oxilian37/FestiCam
Description: diffuse caméras, images et vidéos sur un vidéoprojecteur
 FestiCam compose des modèles (caméras, images, vidéos, dossiers) sur une
 timeline, avec durées et transitions, et les diffuse en direct et en boucle
 sur un vidéoprojecteur branché en second écran.
CONTROLE
fichier="dist/festicam_${version}_${architecture}.deb"
dpkg-deb --root-owner-group -Zxz --build "$paquet" "$fichier"
echo "$fichier"
dpkg-deb --info "$fichier"
