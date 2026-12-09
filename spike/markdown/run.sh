#!/usr/bin/env bash
# SEED and N choose the random cases; SHOW=n prints n differences of each kind.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p target
cargo build --release -q
status=0
for astral in 1 0; do
  echo "== emoji in merge cases: $astral"
  ASTRAL=$astral node generate.mjs target/requests.json target/helper.json
  ./target/release/markdown-spike < target/requests.json > target/rust.json
  node verify.mjs target/requests.json target/helper.json target/rust.json || status=1
done
echo "== emoji in merge cases, against the helper's merge corrected to whole characters"
node reference.mjs
REFERENCE=1 node generate.mjs target/requests.json target/helper.json
./target/release/markdown-spike < target/requests.json > target/rust.json
node verify.mjs target/requests.json target/helper.json target/rust.json || status=1
echo "== R2 peak memory"
node memory.mjs
exit $status
