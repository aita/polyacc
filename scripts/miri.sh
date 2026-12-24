#!/bin/sh
# Run generated Rust parsers under Miri: the driver of every cross-language spec on some of its inputs
# (tests/cross.rs), and the API tests (tests/rust/calc_api.rs). Takes about 15 minutes, and needs
#     rustup +nightly component add miri rust-src
# With an argument, only the tests whose names contain it: scripts/miri.sh cross_calc
set -e
cd "$(dirname "$0")/.."
cargo +nightly miri --version
cargo +nightly miri setup
if [ $# -eq 0 ]; then set -- cross_ rust_calc_api; fi
POLYPACT_MIRI=1 cargo test --release --test cross -- --nocapture --test-threads "${JOBS:-2}" "$@"
