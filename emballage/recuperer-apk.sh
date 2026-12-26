#!/usr/bin/env bash
# Télécharge le dernier APK FestiCam Caméra publié par le workflow Android.
# Usage : recuperer-apk.sh <fichier de destination>
set -euo pipefail
sortie=${1:?fichier de destination}
depot=${GITHUB_REPOSITORY:-Oxilian37/FestiCam}
jeton=${GH_TOKEN:-${GITHUB_TOKEN:-}}
auth=()
[ -n "$jeton" ] && auth=(-H "Authorization: Bearer $jeton")
auth+=(-H "Accept: application/vnd.github+json")

run=$(curl -fsSL "${auth[@]}" \
  "https://api.github.com/repos/$depot/actions/workflows/telephone-apk.yml/runs?status=success&per_page=1" \
  | python3 -c 'import json,sys; runs=json.load(sys.stdin).get("workflow_runs") or [];
print(runs[0]["id"] if runs else "")')
[ -n "$run" ] || { echo "aucune compilation réussie de l'APK"; exit 1; }

# archive: false fait porter à l'artefact le nom du fichier, FestiCam-Camera.apk.
artefact=$(curl -fsSL "${auth[@]}" "https://api.github.com/repos/$depot/actions/runs/$run/artifacts" \
  | python3 -c 'import json,sys
arts=json.load(sys.stdin).get("artifacts") or []
noms=("FestiCam-Camera.apk", "FestiCam-Camera")
choisi=next((a for nom in noms for a in arts if a.get("name")==nom and not a.get("expired")), None)
if choisi is None:
    noms_vus=", ".join(a.get("name","?") for a in arts) or "aucun"
    raise SystemExit("artefact APK introuvable : " + noms_vus)
print(choisi["id"])')

dossier=$(mktemp -d)
trap 'rm -rf "$dossier"' EXIT
curl -fsSL "${auth[@]}" -o "$dossier/telecharge" \
  "https://api.github.com/repos/$depot/actions/artifacts/$artefact/zip"
python3 - "$dossier/telecharge" "$sortie" <<'PY'
import sys, zipfile, pathlib
source, sortie = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
sortie.parent.mkdir(parents=True, exist_ok=True)
if zipfile.is_zipfile(source):
    with zipfile.ZipFile(source) as archive:
        noms = archive.namelist()
        # Un APK est lui-même un zip : AndroidManifest.xml le distingue d'une archive d'artefact.
        if "AndroidManifest.xml" in noms:
            sortie.write_bytes(source.read_bytes())
        else:
            apks = [n for n in noms if n.endswith(".apk")]
            if not apks:
                raise SystemExit("l'archive ne contient pas d'APK")
            sortie.write_bytes(archive.read(apks[0]))
else:
    raise SystemExit("le téléchargement n'est pas un APK")
print(sortie)
PY
