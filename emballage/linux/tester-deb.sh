#!/usr/bin/env bash
# Installe le paquet avec apt sur la machine courante, puis vérifie que FestiCam démarre.
# Usage : tester-deb.sh <paquet.deb> <dossier du rapport>
set -euo pipefail
paquet=$(realpath "$1")
rapport=$2
mkdir -p "$rapport"
export DEBIAN_FRONTEND=noninteractive
. /etc/os-release
echo "=== $PRETTY_NAME ==="

sudo=""
[ "$(id -u)" -eq 0 ] || sudo=sudo
echo "$(date +%T) mise à jour des listes"; $sudo apt-get update -qq
$sudo apt-get install -y -qq "$paquet" >"$rapport/apt.log" 2>&1 || { cat "$rapport/apt.log"; exit 1; }
date +%T; dpkg -s festicam | grep -E '^(Status|Version)'
test -f /usr/share/applications/festicam.desktop
test -f /usr/share/icons/hicolor/scalable/apps/festicam.svg
# Écran virtuel, uniquement pour ce test.
$sudo apt-get install -y -qq xvfb xauth mesa-vulkan-drivers >>"$rapport/apt.log" 2>&1
date +%T; timeout 120 xvfb-run -a -s "-screen 0 1280x800x24" festicam --verifier "$rapport/verification.json"
cat "$rapport/verification.json"
