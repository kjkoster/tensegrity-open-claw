#!/usr/bin/env bash
#
# test.sh — build cateyes' logic, drive.h and sacn.h, for the host and run its tests.
#
# Run from anywhere:  cateyes/test.sh
#
set -euo pipefail
CATEYES_TEST_DIR="${CATEYES_TEST_DIR:-$(cd "$(dirname "$0")/.." && pwd)/target/cateyes-test}"
cd "$(dirname "$0")"

mkdir -p "$CATEYES_TEST_DIR"
c++ -std=c++17 -Wall -Wextra -Werror -I. -o "$CATEYES_TEST_DIR/test" test/test.cpp
"$CATEYES_TEST_DIR/test"
