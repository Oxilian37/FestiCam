#!/usr/bin/env bash
# Installe et lance le paquet dans un conteneur de chaque distribution visée.
set -uo pipefail
paquet=$(realpath "$1")
ici=$(cd "$(dirname "$0")" && pwd)
images=(ubuntu:22.04 ubuntu:24.04 ubuntu:26.04 debian:12 debian:13 linuxmintd/mint21.3-amd64 linuxmintd/mint22-amd64)
journaux=$(mktemp -d)

for image in "${images[@]}"; do
  nom=${image//[:\/]/-}
  (
    timeout 900 docker run --rm -v "$paquet:/tmp/festicam.deb:ro" -v "$ici/tester-deb.sh:/tmp/tester.sh:ro" \
      "$image" bash /tmp/tester.sh /tmp/festicam.deb /tmp/rapport >"$journaux/$nom" 2>&1
    echo $? >"$journaux/$nom.code"
  ) &
done
wait

echecs=0
for image in "${images[@]}"; do
  nom=${image//[:\/]/-}
  code=$(cat "$journaux/$nom.code")
  echo "::group::$image (code $code)"
  cat "$journaux/$nom"
  echo "::endgroup::"
  if [ "$code" -eq 0 ]; then echo "OK      $image"; else echo "ÉCHEC   $image"; echecs=1; fi
done
exit $echecs
