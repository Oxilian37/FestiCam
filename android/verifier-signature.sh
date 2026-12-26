#!/usr/bin/env bash
# Vérifie qu'Android 5 acceptera l'APK, et que la clé n'a pas changé depuis la version précédente.
set -euo pipefail
cd "$(dirname "$0")/.."

apksigner=$(find "$ANDROID_HOME/build-tools" -name apksigner | sort -V | tail -1)
rapport=$("$apksigner" verify --verbose --print-certs --min-sdk-version 21 "$1")
echo "$rapport"
grep -q "^Verified using v1 scheme.*true" <<<"$rapport"
empreinte=$(sed -n 's/.*certificate SHA-256 digest: //p' <<<"$rapport" | head -1)

if [ -z "${CLE_ANDROID_FICHIER:-}" ]; then
  exit 0
fi
attendue=android/empreinte-cle.txt
if [ ! -f "$attendue" ]; then
  echo "::notice title=Empreinte de la clé::À enregistrer dans $attendue : $empreinte"
elif [ "$(tr -d '[:space:]' <"$attendue")" != "$empreinte" ]; then
  echo "::error::La clé de signature a changé ($empreinte). Cette version ne s'installerait pas par-dessus la précédente."
  exit 1
fi
