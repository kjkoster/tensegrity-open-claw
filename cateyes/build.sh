#!/usr/bin/env bash
#
# build.sh — test cateyes' logic on the host, generate generated.h from the rig's source files,
# then compile the firmware for the NodeMCU with the core pinned in sketch.yaml.
#
# Run from anywhere:  cateyes/build.sh
# The image lands in $CATEYES_BUILD_DIR, by default target/cateyes/ under the git-ignored
# workspace target/, beside the Cargo builds. generated.h is git-ignored too.
#
set -euo pipefail
CATEYES_BUILD_DIR="${CATEYES_BUILD_DIR:-$(cd "$(dirname "$0")/.." && pwd)/target/cateyes}"
# A relative value is taken from where build.sh was run, as deploy-chaos-pi.sh reads it, and
# made absolute before the cd below would move it.
case "$CATEYES_BUILD_DIR" in
    /*) ;;
    *) CATEYES_BUILD_DIR="$PWD/$CATEYES_BUILD_DIR" ;;
esac
cd "$(dirname "$0")"

./test.sh
python3 -I generate.py ../clockwork.dot ../clockwork.qxw ../fixtures/cateyes.qxf generated.h
arduino-cli compile --profile nodemcu --warnings all --output-dir "$CATEYES_BUILD_DIR" .
