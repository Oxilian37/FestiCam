#!/usr/bin/env bash
# Télécharge le dernier APK FestiCam Caméra publié par le workflow Android.
# Usage : recuperer-apk.sh <fichier de destination>
set -euo pipefail
sortie=${1:?fichier de destination}
depot=${GITHUB_REPOSITORY:-Oxilian37/FestiCam}
jeton=${GH_TOKEN:-${GITHUB_TOKEN:-}}
auth=()
[ -n "$jeton" ] && auth=(-H "Authorization: Bearer $jeton")

run=$(curl -fsSL "${auth[@]}" \
  "https://api.github.com/repos/$depot/actions/workflows/telephone-apk.yml/runs?status=success&per_page=1" \
  | sed -n 's/.*"id": \([0-9][0-9]*\).*/\1/p' | head -1)
[ -n "$run" ] || { echo "aucune compilation réussie de l'APK"; exit 1; }
artefact=$(curl -fsSL "${auth[@]}" "https://api.github.com/repos/$depot/actions/runs/$run/artifacts" \
  | python3 -c 'import json,sys; arts=json.load(sys.stdin)["artifacts"]; print(next(a["id"] for a in arts if a["name"]=="FestiCam-Camera"))')
dossier=$(mktemp -d)
trap 'rm -rf "$dossier"' EXIT
curl -fsSL "${auth[@]}" -o "$dossier/apk.zip" \
  "https://api.github.com/repos/$depot/actions/artifacts/$artefact/zip"
python3 - "$dossier" "$sortie" <<'PY'
import sys, zipfile, pathlib
dossier, sortie = sys.argv[1], pathlib.Path(sys.argv[2])
with zipfile.ZipFile(pathlib.Path(dossier) / "apk.zip") as archive:
    noms = [n for n in archive.namelist() if n.endswith(".apk")]
    if not noms:
        raise SystemExit("l'archive ne contient pas d'APK")
    sortie.parent.mkdir(parents=True, exist_ok=True)
    sortie.write_bytes(archive.read(noms[0]))
print(sortie)
PY
