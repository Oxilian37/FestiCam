#!/usr/bin/env bash
# Essaie l'APK et le récepteur sur un ou deux émulateurs Android.
# Usage : essai-emulateurs.sh APK PROGRAMME DOSSIER_RAPPORT IMAGE [IMAGE]
#   IMAGE : « 21;default;x86 », comme dans system-images;android-21;default;x86
set -euo pipefail

apk=$(realpath "$1"); programme=$(realpath "$2"); rapport=$3; shift 3
mkdir -p "$rapport"; rapport=$(realpath "$rapport")
outils="$ANDROID_HOME/cmdline-tools/latest/bin"
# avdmanager et l'émulateur n'ont pas le même dossier par défaut quand XDG_CONFIG_HOME existe.
export ANDROID_AVD_HOME="${ANDROID_AVD_HOME:-$HOME/.android/avd}"
mkdir -p "$ANDROID_AVD_HOME"
export PATH="$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$outils:$PATH"

application=fr.festicam.camera
series=(); processus=()
fin() {
  for serie in "${series[@]}"; do
    timeout 20 adb -s "$serie" logcat -d -v time >"$rapport/$serie.log" 2>/dev/null || true
    timeout 10 adb -s "$serie" emu kill >/dev/null 2>&1 || true
  done
}
trap fin EXIT

port=5554
for image in "$@"; do
  nom="essai-$port"
  # sdkmanager lit la licence sur l'entrée standard ; `yes` finit en SIGPIPE, sans gravité.
  (yes || true) | sdkmanager "emulator" "platform-tools" "system-images;android-$image" >/dev/null
  echo no | avdmanager create avd --force -n "$nom" -k "system-images;android-$image" -d "pixel" >/dev/null
  emulator -avd "$nom" -port "$port" -no-window -no-audio -no-boot-anim -no-snapshot -no-metrics \
    -gpu swiftshader_indirect -camera-back "${CAMERA_ARRIERE:-emulated}" -camera-front emulated \
    -memory 2048 >"$rapport/emulator-$port.txt" 2>&1 &
  processus+=($!)
  series+=("emulator-$port")
  port=$((port + 2))
done

for i in "${!series[@]}"; do
  serie=${series[$i]}
  echo "Démarrage de $serie"
  limite=$((SECONDS + 420))
  until [ "$(timeout 10 adb -s "$serie" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; do
    if ! kill -0 "${processus[$i]}" 2>/dev/null || [ $SECONDS -gt $limite ]; then
      echo "::error::$serie n'a pas démarré"; cat "$rapport/emulator-${serie#emulator-}.txt"; exit 1
    fi
    sleep 2
  done
  adb -s "$serie" shell getprop ro.build.version.release
  # Android 5.0 met parfois encore quelques secondes à accepter une installation.
  for essai in 1 2 3 4 5 6; do
    adb -s "$serie" install -r "$apk" && break
    [ "$essai" = 6 ] && exit 1
    sleep 5
  done
  api=$(adb -s "$serie" shell getprop ro.build.version.sdk | tr -d '\r')
  [ "$api" -ge 23 ] && adb -s "$serie" shell pm grant $application android.permission.CAMERA
  timeout 90 adb -s "$serie" shell am start -W -n $application/.ActivitePrincipale
done
sleep 5

nombre=${#series[@]}
essai() {
  local nom=$1; shift
  "$programme" --compte-rendu "$rapport/$nom.json" --telephones "$nombre" "$@" >"$rapport/$nom.txt" 2>&1
}
resumer() {
  jq -r --arg nom "$1" '.telephones[] | "\($nom) : \(.id) \(.largeur)x\(.hauteur) \(.telephone.etat.video.codec // "sans vidéo"), \(.images_par_seconde * 10 | round / 10) images/s, retard \(.retard_ms) ms, suites \(.suites // [] | tostring)"' "$rapport/$1.json"
}
verifier() {
  if essai "$@"; then resumer "$1"; else
    echo "::error::essai « $1 »"; tail -60 "$rapport/$1.txt"; exit 1
  fi
}

echo "== Image"
essai image --secondes 25 &
attente=$!
sleep 15
for serie in "${series[@]}"; do
  timeout 30 adb -s "$serie" exec-out screencap -p >"$rapport/$serie.png" || true
done
wait $attente || { tail -60 "$rapport/image.txt"; exit 1; }
resumer image

echo "== Réglages demandés par l'ordinateur"
verifier reglages --secondes 8 --parcours

echo "== Application fermée puis rouverte"
(
  sleep 14
  for serie in "${series[@]}"; do adb -s "$serie" shell am force-stop $application; done
  sleep 6
  for serie in "${series[@]}"; do
    adb -s "$serie" shell am start -n $application/.ActivitePrincipale
  done
) >/dev/null &
verifier reprise --secondes 8 --reprise
