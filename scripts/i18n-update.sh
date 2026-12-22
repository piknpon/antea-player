#!/usr/bin/env bash
# Actualiza la traducción al inglés de la interfaz (crates/ui-qml/i18n) con las
# cadenas qsTr de los QML y falla si queda alguna sin traducir.
# Las cadenas nuevas se traducen en el .ts (a mano o con Qt Linguist).
# Requiere lupdate y lrelease (qttools); en NixOS: nix-shell --run ./scripts/i18n-update.sh
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
TS=crates/ui-qml/i18n/antea-player_en.ts
lupdate -silent -no-obsolete crates/ui-qml/qml/*.qml -source-language es -target-language en -ts "$TS"
summary="$(lrelease "$TS" -qm /dev/null 2>&1 | tail -1)"
echo "$summary"
if grep -q '<translation type="unfinished"' "$TS"; then
    echo "Faltan traducciones en $TS:" >&2
    grep -B3 '<translation type="unfinished"' "$TS" | grep -o '<source>[^<]*' | sed 's/<source>/  /' >&2
    exit 1
fi
