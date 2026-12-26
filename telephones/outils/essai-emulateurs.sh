#!/usr/bin/env bash
# Essaie l'APK et le récepteur sur un ou deux émulateurs Android.
# Usage : essai-emulateurs.sh APK PROGRAMME DOSSIER_RAPPORT IMAGE [IMAGE]
#   IMAGE : « 21;default;x86 », comme dans system-images;android-21;default;x86
set -euo pipefail

apk=$(realpath "$1"); programme=$(realpath "$2"); rapport=$3; shift 3
mkdir -p "$rapport"; rapport=$(realpath "$rapport")
outils="$ANDROID_HOME/cmdline-tools/latest/bin"
export PATH="$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$outils:$PATH"

application=fr.festicam.camera
series=()
fin() {
  for serie in "${series[@]}"; do
    adb -s "$serie" logcat -d -v time >"$rapport/$serie.log" 2>/dev/null || true
    adb -s "$serie" emu kill >/dev/null 2>&1 || true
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
  series+=("emulator-$port")
  port=$((port + 2))
done

for serie in "${series[@]}"; do
  echo "Démarrage de $serie"
  timeout 420 bash -c "
    adb -s $serie wait-for-device
    until [ \"\$(adb -s $serie shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')\" = 1 ]; do sleep 2; done"
  adb -s "$serie" shell getprop ro.build.version.release
  # Android 5.0 met parfois encore quelques secondes à accepter une installation.
  for essai in 1 2 3 4 5 6; do
    adb -s "$serie" install -r "$apk" && break
    [ "$essai" = 6 ] && exit 1
    sleep 5
  done
  api=$(adb -s "$serie" shell getprop ro.build.version.sdk | tr -d '\r')
  [ "$api" -ge 23 ] && adb -s "$serie" shell pm grant $application android.permission.CAMERA
  adb -s "$serie" shell am start -W -n $application/.ActivitePrincipale
done
sleep 5

essayer() {
  echo "::group::$1"
  "$programme" --compte-rendu "$rapport/$1.json" --secondes "$2" --telephones "$3" 2>&1
  echo "::endgroup::"
}
essayer image 30 ${#series[@]}

for serie in "${series[@]}"; do
  adb -s "$serie" exec-out screencap -p >"$rapport/$serie.png" || true
done
