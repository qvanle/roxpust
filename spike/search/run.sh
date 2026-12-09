#!/usr/bin/env bash
# Needs Docker. `./run.sh down` removes the container. MEM limits its memory (e.g. MEM=512m).
set -euo pipefail
cd "$(dirname "$0")"
NAME=roxpust-spike-meili
IMAGE=getmeili/meilisearch:v1.60.0
docker rm -f $NAME >/dev/null 2>&1 || true
[ "${1:-}" = down ] && { docker volume rm -f $NAME >/dev/null; exit 0; }
docker volume rm -f $NAME >/dev/null
cargo build --release -q
docker run -d --name $NAME ${MEM:+--memory $MEM --memory-swap $MEM} -p 127.0.0.1:7701:7700 -v $NAME:/meili_data \
  -e MEILI_MASTER_KEY=spike-key-not-secret -e MEILI_NO_ANALYTICS=true ${MEM:+-e MEILI_MAX_INDEXING_MEMORY=256MiB} $IMAGE >/dev/null
until curl -fs http://127.0.0.1:7701/health >/dev/null; do sleep 1; done
mem() { echo "memory $1: $(docker stats --no-stream --format '{{.MemUsage}}' $NAME) (docker stats), anonymous $(docker exec $NAME sh -c "awk '\$1==\"anon\"{printf \"%.0f MiB\", \$2/1048576}' /sys/fs/cgroup/memory.stat")"; }
mem "empty"
bin=./target/release/search-spike
$bin load
mem "after indexing"
echo "index on disk: $(docker exec $NAME du -sh /meili_data | cut -f1)"
echo "== tuned settings"
$bin check
$bin latency
mem "after queries"
echo "== Meilisearch's default ranking and typo rules, for comparison"
$bin settings default
$bin check | grep -v '^PASS'
echo "== tuned, with typo tolerance off"
$bin settings notypo
$bin check | grep -v '^PASS'
$bin settings tuned
echo "== after a restart"
docker restart $NAME >/dev/null
until curl -fs http://127.0.0.1:7701/health >/dev/null; do sleep 1; done
mem "restarted, idle"
$bin latency
mem "restarted, after queries"
