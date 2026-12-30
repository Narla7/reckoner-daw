#!/usr/bin/env bash
# Build the DAW and add "Reckoner DAW" to the desktop app launcher.
set -euo pipefail
daw="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cargo build --release --manifest-path "$daw/Cargo.toml"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$apps"
sed -e "s|@EXEC@|$daw/target/release/reckoner-daw|g" \
    -e "s|@PATH@|$daw|g" \
    "$daw/reckoner-daw.desktop" > "$apps/reckoner-daw.desktop.tmp"
mv "$apps/reckoner-daw.desktop.tmp" "$apps/reckoner-daw.desktop"
printf 'installed %s\n' "$apps/reckoner-daw.desktop"
