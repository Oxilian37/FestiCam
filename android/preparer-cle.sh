#!/usr/bin/env bash
# Pose la clé du secret GitHub CLE_ANDROID hors du dépôt, et la signale à Gradle.
set -euo pipefail

if [ -z "${CLE_ANDROID:-}" ]; then
  echo "::warning title=Clé provisoire::Le secret CLE_ANDROID manque. L'APK est signé avec une clé jetable : il faudra désinstaller l'application avant d'installer la version suivante. Voir android/CLE-DE-SIGNATURE.md."
  exit 0
fi

# Le mot de passe ne protège rien ici : c'est le secret GitHub qui protège la clé.
mot_de_passe=festicam
fichier="$RUNNER_TEMP/festicam.p12"
(umask 077 && tr -d '[:space:]' <<<"$CLE_ANDROID" | base64 -d >"$fichier") \
  || { echo "::error::Le secret CLE_ANDROID n'est pas lisible. Voir android/CLE-DE-SIGNATURE.md."; exit 1; }
alias_cle=$(keytool -J-Duser.language=en -list -keystore "$fichier" -storetype pkcs12 -storepass "$mot_de_passe" \
  | sed -n 's/^\(.*\), [A-Z][a-z]* [0-9]*, [0-9]*, PrivateKeyEntry.*/\1/p' | head -1)
[ -n "$alias_cle" ] || { echo "::error::Aucune clé privée dans CLE_ANDROID."; exit 1; }
{
  echo "CLE_ANDROID_FICHIER=$fichier"
  echo "CLE_ANDROID_ALIAS=$alias_cle"
  echo "CLE_ANDROID_MOT_DE_PASSE=$mot_de_passe"
} >>"$GITHUB_ENV"
