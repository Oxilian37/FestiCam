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
  # Par défaut, chaque téléphone virtuel réserve plus de 7 Go.
  sed -i '/^disk.dataPartition.size/d' "$ANDROID_AVD_HOME/$nom.avd/config.ini"
  echo "disk.dataPartition.size=2G" >>"$ANDROID_AVD_HOME/$nom.avd/config.ini"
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
  # « L'interface système ne répond pas » recouvrirait l'application sur une machine lente.
  adb -s "$serie" shell settings put global hide_error_dialogs 1
  # Android 5.0 met parfois encore quelques secondes à accepter une installation.
  for essai in 1 2 3 4 5 6; do
    adb -s "$serie" install -r "$apk" && break
    [ "$essai" = 6 ] && exit 1
    sleep 5
  done
  api=$(adb -s "$serie" shell getprop ro.build.version.sdk | tr -d '\r')
  [ "$api" -ge 23 ] && adb -s "$serie" shell pm grant $application android.permission.CAMERA
  timeout 90 adb -s "$serie" shell am start -W -n $application/.ActivitePrincipale
  # Couche aussi le téléphone virtuel dans son décor : l'image doit alors arriver droite.
  adb -s "$serie" emu rotate >/dev/null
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

echo "== Réglages touchés sur le téléphone"
# Android 5.0 remplace chaque caractère hors ASCII par « ? » dans le dump uiautomator.
ascii_dump() {
  python3 -c 'import sys; print("".join(c if ord(c) < 128 else "?" for c in sys.argv[1]))' "$1"
}
cadre_de() {
  local xml=$1 attribut=$2
  printf '%s' "$xml" | tr '>' '\n' | grep -F "$attribut" \
    | sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' | head -1
}
# Le dump peut être en portrait alors que « input tap » attend l'écran tourné.
toucher_vers_ecran() {
  local serie=$1 x=$2 y=$3 rotation largeur hauteur racine_l racine_h
  rotation=$(timeout 10 adb -s "$serie" shell dumpsys window displays | tr -d '\r' \
    | sed -n 's/.*mDisplayRotation=ROTATION_\([0-9]*\).*/\1/p' | head -1) || true
  [ -n "$rotation" ] || rotation=$(timeout 10 adb -s "$serie" shell dumpsys window | tr -d '\r' \
    | sed -n 's/.*mRotation=\([0-3]\).*/\1/p' | head -1) || true
  case "$rotation" in
    90) rotation=1 ;;
    180) rotation=2 ;;
    270) rotation=3 ;;
  esac
  read -r largeur hauteur <<<"$(timeout 10 adb -s "$serie" shell wm size | tr -d '\r' \
    | sed -n 's/.*size: \([0-9]*\)x\([0-9]*\).*/\1 \2/p' | tail -1)"
  read -r racine_l racine_h <<<"$(printf '%s' "$4" | tr '>' '\n' \
    | sed -n 's/.*bounds="\[0,0\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2/p' | head -1)"
  if [ "$racine_l" = "$largeur" ] && [ "$racine_h" = "$hauteur" ]; then
    case "$rotation" in
      1) echo "$y $((largeur - x))" ;;
      2) echo "$((largeur - x)) $((hauteur - y))" ;;
      3) echo "$((hauteur - y)) $x" ;;
      *) echo "$x $y" ;;
    esac
  else
    echo "$x $y"
  fi
}
# Touche l'élément de l'écran dont un attribut a cette valeur.
toucher() {
  local serie=$1 attribut=$2 xml cadre x y ascii
  for _ in 1 2 3 4 5; do
    timeout 30 adb -s "$serie" shell uiautomator dump /data/local/tmp/ecran.xml >/dev/null 2>&1 || true
    xml=$(timeout 10 adb -s "$serie" shell cat /data/local/tmp/ecran.xml | tr -d '\r') || true
    cadre=$(cadre_de "$xml" "$attribut") || true
    if [ -z "$cadre" ]; then
      ascii=$(ascii_dump "$attribut")
      [ "$ascii" != "$attribut" ] && cadre=$(cadre_de "$xml" "$ascii") || true
    fi
    if [ -n "$cadre" ]; then
      read -r gauche haut droite bas <<<"$cadre"
      read -r x y <<<"$(toucher_vers_ecran "$serie" $(((gauche + droite) / 2)) $(((haut + bas) / 2)) "$xml")"
      adb -s "$serie" shell input tap "$x" "$y"
      return
    fi
    sleep 1
  done
  echo "::error::$serie : « $attribut » n'est pas à l'écran"; return 1
}
reglages_de() {
  jq -r --arg id "android:$2" '.telephones[] | select(.id == $id).telephone.etat | "\(.objectif) \(.qualite) \(.rotation) \(.miroir)"' "$rapport/$1.json"
}
essai telephone --secondes 60 &
attente=$!
sleep 5
for serie in "${series[@]}"; do
  # Les réglages sont les boutons d’avant la maquette : caméra, rotation, miroir, qualité.
  toucher "$serie" 'text="Caméra arrière"'
  toucher "$serie" 'text="Rotation : 0°"'
  toucher "$serie" 'text="Miroir : non"'
  toucher "$serie" 'text="Qualité : 720p"'
  toucher "$serie" 'text="432p"'
done
wait $attente || { tail -60 "$rapport/telephone.txt"; exit 1; }
resumer telephone
for serie in "${series[@]}"; do
  avant=$(reglages_de reglages "$serie"); apres=$(reglages_de telephone "$serie")
  echo "$serie : $avant, puis $apres"
  [ "$avant" = "arriere 720p 0 false" ] && [ "$apres" = "avant 432p 90 true" ] \
    || { echo "::error::$serie : les réglages touchés ne sont pas arrivés"; exit 1; }
done

echo "== Application fermée puis rouverte"
(
  sleep 26
  for serie in "${series[@]}"; do adb -s "$serie" shell am force-stop $application; done
  sleep 10
  for serie in "${series[@]}"; do
    adb -s "$serie" shell am start -n $application/.ActivitePrincipale
  done
) >/dev/null &
verifier reprise --secondes 20 --reprise
