#!/usr/bin/env bash
# Construit dist/festicam-essai-telephones_<version>_<architecture>.deb.
set -euo pipefail
cd "$(dirname "$0")/../.."

nom=festicam-essai-telephones
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
architecture=$(dpkg --print-architecture)
racine=$(mktemp -d)
trap 'rm -rf "$racine"' EXIT
paquet="$racine/$nom"

install -Dm755 target/release/examples/essai-telephones "$paquet/usr/bin/$nom"
apk=${APK:-../android/app/build/outputs/apk/release/app-release.apk}
[ -f "$apk" ] || { echo "APK introuvable : $apk"; exit 1; }
install -Dm644 "$apk" "$paquet/usr/share/festicam-essai-telephones/FestiCam-Camera.apk"
install -d "$paquet/usr/share/applications" "$paquet/DEBIAN" dist
cat > "$paquet/usr/share/applications/$nom.desktop" <<'BUREAU'
[Desktop Entry]
Type=Application
Name=FestiCam, essai des téléphones
Comment=Montre l'image des téléphones branchés en USB
Exec=festicam-essai-telephones
Icon=camera-video
Terminal=false
Categories=AudioVideo;Video;
BUREAU

mkdir -p "$racine/travail/debian"
printf 'Source: %s\n\nPackage: %s\nArchitecture: any\n' $nom $nom > "$racine/travail/debian/control"
liees=$(cd "$racine/travail" && dpkg-shlibdeps -O "$paquet/usr/bin/$nom" 2>/dev/null \
  | sed -n 's/^shlibs:Depends=//p')
# Bibliothèques chargées à l'exécution, invisibles pour dpkg-shlibdeps.
chargees="libegl1, libgl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0"
# Règles udev : sans elles, un utilisateur ordinaire n'a pas accès au téléphone.
adb="adb, android-sdk-platform-tools-common"

cat > "$paquet/DEBIAN/control" <<CONTROLE
Package: $nom
Version: $version
Section: video
Priority: optional
Architecture: $architecture
Installed-Size: $(du -sk "$paquet/usr" | cut -f1)
Depends: $liees, $chargees, $adb
Maintainer: Jautrou Lilian <Oxilian37@users.noreply.github.com>
Homepage: https://github.com/Oxilian37/FestiCam
Description: essai de FestiCam Caméra avec un téléphone branché en USB
 Montre en direct l'image des téléphones Android qui exécutent FestiCam Caméra.
CONTROLE
fichier="dist/${nom}_${version}_${architecture}.deb"
dpkg-deb --root-owner-group -Zxz --build "$paquet" "$fichier"
dpkg-deb --info "$fichier"
