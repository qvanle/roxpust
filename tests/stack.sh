#!/usr/bin/env bash
# Checks the running roxpust container. Called by `make it`.
set -euo pipefail
APP=http://localhost:8080${BASE%/}
MANAGEMENT=http://localhost:9090/api/actuator
compose() { eval "$COMPOSE_CMD $*"; }
status() { curl -s -o /dev/null -w '%{http_code}' --max-time 10 "$1"; }
check() { if [[ "$2" == "$3" ]]; then echo "PASS $1"; else echo "FAIL $1: got '$2', want '$3'"; exit 1; fi; }
trap 'compose start postgres >/dev/null 2>&1 || true' EXIT

check "container is healthy" "$(docker inspect -f '{{.State.Health.Status}}' "$(compose ps -q roxpust)")" healthy
check "health" "$(curl -s "$APP/api/health")" '{"role":"all","status":"up"}'
check "liveness" "$(status "$MANAGEMENT/health/liveness")" 200
check "readiness" "$(status "$MANAGEMENT/health/readiness")" 200
metrics=$(curl -s "$MANAGEMENT/prometheus")
for name in http_server_requests_seconds_count db_pool_connections process_resident_memory_bytes; do
  grep -q "^$name" <<<"$metrics" && echo "PASS metric $name" || { echo "FAIL metric $name"; exit 1; }
done
compose logs --no-log-prefix roxpust | python3 -I -c '
import json, sys
lines = [json.loads(l) for l in sys.stdin if l.strip()]
assert all("@timestamp" in l and "log.level" in l and "message" in l for l in lines), "a line lacks a field"
assert any("requestId" in l for l in lines), "no line has a requestId"
print(f"PASS {len(lines)} log lines are JSON")'

python3 -I tests/signin.py "$APP"

compose stop postgres >/dev/null 2>&1
check "readiness with the database stopped" "$(status "$MANAGEMENT/health/readiness")" 503
check "liveness with the database stopped" "$(status "$MANAGEMENT/health/liveness")" 200
compose start postgres >/dev/null 2>&1
for _ in $(seq 30); do [[ "$(status "$MANAGEMENT/health/readiness")" == 200 ]] && break; sleep 1; done
check "readiness after it returns" "$(status "$MANAGEMENT/health/readiness")" 200
