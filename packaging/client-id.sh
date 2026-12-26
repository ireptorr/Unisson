#!/bin/sh
# Affiche le Client ID qu'une version livrée contient, juste avant l'adresse de son serveur.
set -eu
id=$(unzip -p "$1" Unisson/unisson.exe | grep -aoE '[0-9a-f]{32}https://' | head -n 1 | cut -c1-32)
[ -n "$id" ] || { echo "Pas de Client ID dans $1." >&2; exit 1; }
echo "$id"
