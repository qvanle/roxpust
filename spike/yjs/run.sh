#!/usr/bin/env bash
# SEED and N choose the random scenarios.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p target
cargo build --release -q
node generate.mjs target/cases.json
./target/release/yjs-spike < target/cases.json > target/rust.json
node verify.mjs target/cases.json target/rust.json
