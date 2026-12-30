#!/usr/bin/env bash
# Launch Reckoner DAW. Builds the release binary on first run.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
bin="$here/target/release/reckoner-daw"
if [ ! -x "$bin" ]; then
    cargo build --release --manifest-path "$here/Cargo.toml"
fi
exec "$bin" "$@"
