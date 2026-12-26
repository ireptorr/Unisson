#!/bin/sh
# Met une version en ligne depuis GitHub Actions : publier.sh fichier.zip 1.2.3
#
# GitHub signe un jeton qui nomme ce dépôt, la version et l'empreinte du fichier. Le serveur
# l'exige pour publier, et chaque application le vérifie avant d'installer.
set -eu
file=$1 version=$2
sha256=$(sha256sum "$file" | cut -d' ' -f1)
proof=$(curl -fsS -G "$ACTIONS_ID_TOKEN_REQUEST_URL" --data-urlencode "audience=unisson $version $sha256" \
    -H "Authorization: Bearer $ACTIONS_ID_TOKEN_REQUEST_TOKEN" | jq -r .value)

# Le serveur vient d'être mis à jour : il peut lui falloir quelques secondes pour être partout.
curl -sS --fail-with-body --retry 5 --retry-delay 5 --retry-all-errors -T "$file" "$UNISSON_SERVER/version" \
    -H "Authorization: Bearer $proof" -H "x-unisson-version: $version" -H "x-unisson-sha256: $sha256"
echo

online=$(curl -fsS "$UNISSON_SERVER/Unisson-windows.zip" | sha256sum | cut -d' ' -f1)
[ "$online" = "$sha256" ] || { echo "Le fichier en ligne n'est pas celui qui a été envoyé." >&2; exit 1; }
echo "Unisson $version est en ligne."
