#!/usr/bin/env bash
# tools/make-latest.sh - erzeugt latest.json aus den Build-Artefakten
# Aufruf: tools/make-latest.sh 1.0.2 "Was neu ist" artifacts
set -euo pipefail

VERSION="${1:?Aufruf: $0 VERSION \"NOTES\" ORDNER}"
NOTES="${2:?Notes fehlen}"
DIR="${3:?Ordner mit den Artefakten fehlt}"
BASE="https://nyx-launcher.at/download"
PUB_DATE="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

command -v jq >/dev/null || { echo "jq fehlt: sudo pacman -S jq"; exit 1; }

find_one() { find "$DIR" -type f -name "$1" -print -quit; }

WIN_EXE="$(find_one "Nyx_${VERSION}_x64-setup.exe")"
[ -n "$WIN_EXE" ] || { echo "Windows-Installer Nyx_${VERSION}_x64-setup.exe fehlt in $DIR"; exit 1; }
[ -f "${WIN_EXE}.sig" ] || { echo ".sig zur Windows-Datei fehlt"; exit 1; }

WNAME="$(basename "$WIN_EXE")"
WSIG="$(tr -d '\r\n' < "${WIN_EXE}.sig")"
echo "SHA-256 $WNAME: $(sha256sum "$WIN_EXE" | cut -d' ' -f1)"

LIN_ENTRY='{}'
LIN_APP="$(find_one "Nyx_${VERSION}_amd64.AppImage")"
if [ -n "$LIN_APP" ] && [ -f "${LIN_APP}.sig" ]; then
  LNAME="$(basename "$LIN_APP")"
  LSIG="$(tr -d '\r\n' < "${LIN_APP}.sig")"
  echo "SHA-256 $LNAME: $(sha256sum "$LIN_APP" | cut -d' ' -f1)"
  LIN_ENTRY="$(jq -n --arg s "$LSIG" --arg u "$BASE/$LNAME" '{"linux-x86_64": {signature: $s, url: $u}}')"
else
  echo "WARNUNG: AppImage oder .sig fehlt, latest.json enthält nur Windows."
fi

jq -n \
  --arg v "$VERSION" --arg n "$NOTES" --arg d "$PUB_DATE" \
  --arg s "$WSIG" --arg u "$BASE/$WNAME" \
  --argjson lin "$LIN_ENTRY" \
  '{version: $v, notes: $n, pub_date: $d,
    platforms: ({"windows-x86_64": {signature: $s, url: $u}} + $lin)}' > latest.json

echo "latest.json geschrieben:"
cat latest.json
