#!/usr/bin/env bash
# #179 R1, R2, R4 against the running stack (see run.sh). Signs in through Java, then uses the one cookie on both.
set -uo pipefail
cd "$(dirname "$0")"
ROX=${ROXPRO:-../../example/roxpro}
RUST_SIDE=http://localhost:8080/pma        # Traefik: /api/v1/me goes to Rust, everything else to Java
JAVA_SIDE=http://localhost:8089/pma        # Java directly
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
failed=0
ok() { if [[ "$2" == "$3" ]]; then echo "PASS $1"; else echo "FAIL $1: got '$2', want '$3'"; failed=1; fi; }
sql() { docker exec -i roxpro-postgres-1 psql -v ON_ERROR_STOP=1 -U roxpro -d roxpro -Atq -c "$1"; }
password() { python3 -I -c 'import json,sys;print(next(u for u in json.load(open(sys.argv[1]))["users"] if u["username"]==sys.argv[2])["credentials"][0]["value"])' "$ROX/deploy/keycloak/realm-test.json" "$1"; }

sign_in() { # $1 user, $2 cookie jar
  local page action kc
  page=$(curl -s -c "$2" -b "$2" -L -D "$tmp/headers" "$RUST_SIDE/auth/login")
  # Keycloak's cookies are Secure on plain http, which curl will not keep for keycloak.localhost: carry them by hand
  kc=$(grep -i '^set-cookie:' "$tmp/headers" | grep -v ROXSESSION | sed 's/^[^:]*: *//; s/;.*//' | tr -d '\r' | paste -sd ';' -)
  action=$(grep -o 'action="[^"]*"' <<<"$page" | head -1 | sed 's/^action="//; s/"$//; s/&amp;/\&/g')
  local callback
  callback=$(curl -s -o /dev/null -w '%{redirect_url}' -H "Cookie: $kc" --data-urlencode "username=$1" --data-urlencode "password=$(password "$1")" "$action")
  curl -s -o /dev/null -c "$2" -b "$2" -L "$callback"
}
code() { curl -s -o "$tmp/body" -D "$tmp/head" -w '%{http_code}' "$@"; }
field() { python3 -I -c 'import json,sys;print(json.load(open(sys.argv[1])).get(sys.argv[2]))' "$1" "$2"; }
served_by() { grep -i '^x-served-by:' "$tmp/head" | tr -d '\r' | awk '{print $2}'; }
last_seen() { sql "select ('x' || encode(substring(a.attribute_bytes from 75 for 8), 'hex'))::bit(64)::bigint from spring_session s join spring_session_attributes a on a.session_primary_id = s.primary_id and a.attribute_name = 'rox.lastSeen' where s.session_id = '$1'"; }
set_last_seen() { sql "update spring_session_attributes a set attribute_bytes = substring(attribute_bytes from 1 for 74) || int8send((extract(epoch from now()) * 1000)::bigint - $2 * 3600000::bigint) from spring_session s where a.session_primary_id = s.primary_id and a.attribute_name = 'rox.lastSeen' and s.session_id = '$1'"; }
session_id() { awk '$6 == "ROXSESSION" {print $7}' "$1" | base64 -d; }

sql "update users set theme = 'system', disabled_at = null"
sign_in member1 "$tmp/jar"
sid=$(session_id "$tmp/jar")

echo "== R2 routing"
ok "/api/v1/me is served by Rust" "$(code -b "$tmp/jar" $RUST_SIDE/api/v1/me; served_by)" "200rust"
cp "$tmp/body" "$tmp/rust.json"
ok "/api/v1/me/tokens is still Java's" "$(code -b "$tmp/jar" $RUST_SIDE/api/v1/me/tokens; served_by)" "200"

echo "== R1 one session, one CSRF token"
ok "Java answers 200 for the same cookie" "$(code -b "$tmp/jar" $JAVA_SIDE/api/v1/me)" 200
cp "$tmp/body" "$tmp/java.json"
ok "Rust and Java return the same body" "$(python3 -I -c 'import json,sys;a,b=(json.load(open(p)) for p in sys.argv[1:]);print("same" if a==b else {k:(a.get(k,"<absent>"),b.get(k,"<absent>")) for k in a.keys()|b.keys() if a.get(k,"<absent>")!=b.get(k,"<absent>")})' "$tmp/rust.json" "$tmp/java.json")" same
token=$(field "$tmp/rust.json" csrfToken)
patch() { code -b "$tmp/jar" -X PATCH -H 'Content-Type: application/json' -H "Origin: http://localhost:8080" "$@"; }
ok "write to Rust without the token is refused" "$(patch -d '{"theme":"dark"}' $RUST_SIDE/api/v1/me)" 403
ok "write to Rust with the token succeeds" "$(patch -H "X-CSRF-Token: $token" -d '{"theme":"dark"}' $RUST_SIDE/api/v1/me)" 200
ok "Java reads what Rust wrote" "$(code -b "$tmp/jar" $JAVA_SIDE/api/v1/me >/dev/null; field "$tmp/body" theme)" dark
ok "Java accepts the token Rust returned" "$(patch -H "X-CSRF-Token: $token" -d '{"theme":"light"}' $JAVA_SIDE/api/v1/me)" 200

echo "== R1 session limits"
set_last_seen "$sid" 11
before=$(last_seen "$sid")
ok "Rust accepts a session idle for 11 hours" "$(code -b "$tmp/jar" $RUST_SIDE/api/v1/me)" 200
ok "and moves Java's last-seen time forward" "$(( $(last_seen "$sid") - before > 10 * 3600000 ))" 1
ok "Java reads the value Rust wrote" "$(code -b "$tmp/jar" $JAVA_SIDE/api/v1/me)" 200
set_last_seen "$sid" 13
ok "Rust refuses a session idle for 13 hours" "$(code -b "$tmp/jar" $RUST_SIDE/api/v1/me)" 401
ok "and Java agrees" "$(code -b "$tmp/jar" $JAVA_SIDE/api/v1/me)" 401

sign_in member1 "$tmp/jar2"
ok "sign in again" "$(code -b "$tmp/jar2" $RUST_SIDE/api/v1/me)" 200
token=$(field "$tmp/body" csrfToken)
ok "sign out everywhere on Java" "$(code -b "$tmp/jar2" -X POST -H "X-CSRF-Token: $token" $JAVA_SIDE/api/v1/me/sign-out-everywhere)" 204
ok "Rust refuses the ended session" "$(code -b "$tmp/jar2" $RUST_SIDE/api/v1/me)" 401
sign_in member1 "$tmp/jar3"
sql "update users set disabled_at = now() where handle = 'member1'"
ok "Rust refuses a disabled user" "$(code -b "$tmp/jar3" $RUST_SIDE/api/v1/me)" 401
sql "update users set disabled_at = null, theme = 'system' where handle = 'member1'"
ok "Rust refuses no cookie" "$(code $RUST_SIDE/api/v1/me)" 401

echo "== R4 only Java migrates"
sql "insert into flyway_schema_history (installed_rank, version, description, type, script, checksum, installed_by, execution_time, success) values (9999, '999', 'spike', 'SQL', 'spike', 0, 'spike', 0, true)"
out=$(docker run --rm --network roxpro_default -e DATABASE_URL=postgres://roxpro:roxpro-local@postgres:5432/roxpro roxpro-rust sidecar-spike 2>&1); status=$?
sql "delete from flyway_schema_history where installed_rank = 9999"
ok "Rust refuses to start on a newer schema" "$status $(grep -o 'refusing to start' <<<"$out")" "1 refusing to start"

exit $failed
