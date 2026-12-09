#!/usr/bin/env bash
# #179: needs Docker. Builds roxpro's local stack with Rust and Traefik added, RESETS its test data, then checks.
# Remove the stack afterwards with: ./run.sh down
set -euo pipefail
cd "$(dirname "$0")"
export SPIKE_DIR=$PWD
ROXPRO=${ROXPRO:-$(cd ../../example/roxpro && pwd)}
export ROXPRO
compose() { (cd "$ROXPRO" && docker-compose -f deploy/compose.yaml -f "$SPIKE_DIR/compose.yaml" --env-file deploy/compose.env "$@"); }
if [[ "${1:-}" == down ]]; then compose down -v; exit; fi
cargo test -q
compose up -d --build --wait
"$ROXPRO/tools/seed.sh" --reset
status=0
./check.sh || status=1
echo "== R3 shared jobs (about 90 s)"
./jobs.sh 60 || status=1
exit $status
