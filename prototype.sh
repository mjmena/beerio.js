#!/bin/sh
# PROTOTYPE, not for main: runs the app with the Next race variants.
cd "$(dirname "$0")" || exit 1
export PORT="${PORT:-3100}"
echo "Open http://localhost:$PORT/10/coop?variant=A (then B and C, with the arrow keys)"
exec nix develop -c cargo run
