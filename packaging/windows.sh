#!/bin/sh
# Fabrique Unisson-windows.zip depuis Linux, et version.json qui le décrit
# aux applications déjà installées.
#
#   UNISSON_SERVER=https://… packaging/windows.sh [profil]
#
# Avec UNISSON_CLIENT_ID en plus, tous ceux qui reçoivent ce zip partagent ce Client ID et son quota.
#
# Profil `release` pour livrer (par défaut), `essai` pour essayer vite un changement.
# Il faut la cible x86_64-pc-windows-gnu de Rust, mingw-w64 et zip.
set -eu
cd "$(dirname "$0")/.."
: "${UNISSON_SERVER:?}"
profile=${1:-release}
target=x86_64-pc-windows-gnu
built=${CARGO_TARGET_DIR:-target}
cargo build --locked --profile "$profile" --target "$target" -p unisson

# La version de la bibliothèque WebView2 est celle que Cargo.lock retient.
sources=$(cargo metadata --locked --format-version 1 --filter-platform "$target" |
    sed 's/.*"manifest_path":"\([^"]*webview2-com-sys[^"]*\)Cargo\.toml".*/\1/')

rm -rf "$built/livraison"
mkdir -p "$built/livraison/Unisson"
cp "$built/$target/$profile/unisson.exe" "$sources/x64/WebView2Loader.dll" LICENSE "$built/livraison/Unisson/"
sed 's/$/\r/' packaging/LISEZ-MOI.txt > "$built/livraison/Unisson/LISEZ-MOI.txt"
(cd "$built/livraison" && zip -qr Unisson-windows.zip Unisson)
version=$(cargo metadata --locked --no-deps --format-version 1 | sed 's/.*"name":"unisson","version":"\([^"]*\)".*/\1/')
sha256=$(sha256sum "$built/livraison/Unisson-windows.zip" | cut -d' ' -f1)
printf '{"version":"%s","sha256":"%s"}\n' "$version" "$sha256" > "$built/livraison/version.json"
echo "Unisson $version : $built/livraison/Unisson-windows.zip"
