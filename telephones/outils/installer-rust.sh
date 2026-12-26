#!/usr/bin/env bash
# Installe la chaîne stable. Réessaie si le réseau du runner ne répond pas.
set -euo pipefail
for essai in 1 2 3 4 5; do
  if rustup toolchain install stable --profile minimal "$@" && rustup default stable; then
    exit 0
  fi
  echo "Nouvel essai d'installation de Rust ($essai/5)"
  sleep $((essai * 4))
done
exit 1
