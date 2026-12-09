# roxpust: make build | test | lint | it | e2e | run | up | seed | down
SHELL := /bin/bash
BASE ?= /pma
# DOCKER_COMPOSE ?= docker-compose for the standalone v1 binary
DOCKER_COMPOSE ?= docker compose
COMPOSE := ROX_BASE_PATH=$(BASE) $(DOCKER_COMPOSE) -f deploy/dev/compose.yaml --env-file deploy/dev/compose.env
# the stack's Postgres as seen from this machine
HOST_DB := postgresql://roxpust:roxpust-local@localhost:5432/roxpust

.PHONY: build test lint it e2e load run up seed down

build:
	cargo build --release --locked

test:
	cargo test --locked

lint:
	cargo fmt --check
	cargo clippy --all-targets --locked -- -D warnings

up:
	$(COMPOSE) up -d --build --wait

down:
	$(COMPOSE) down -v

# empties the stack's database and loads the test data
seed:
	COMPOSE_CMD='$(COMPOSE)' deploy/dev/seed/seed.sh

# against the compose stack; stops its Postgres for a moment
it: up
	ROX_IT_STACK=required \
	DATABASE_URL=$(HOST_DB) cargo test --locked -- --ignored
	COMPOSE_CMD='$(COMPOSE)' deploy/dev/seed/seed.sh
	COMPOSE_CMD='$(COMPOSE)' BASE=$(BASE) tests/stack.sh

# browser tests against the stack with fresh test data; needs
# Node 22+. E2E picks the specs; EXEMPT names tests that wait for later work (none now)
E2E ?= ac-1/ ac-2/ ac-3/
EXEMPT ?=
e2e: up seed
	npm ci --ignore-scripts
	cd e2e && npx playwright install chromium
	cd e2e && ROX_ORIGIN=http://localhost:8080 ROX_BASE_PATH=$(BASE) npx playwright test $(E2E) $(if $(EXEMPT),--grep-invert '$(EXEMPT)')

# load tests: p95 per docs and task endpoint and page with 20,000 docs and stories; long, never part of
# `make e2e`. LATER names what is not built yet (nothing now)
LATER ?=
load: up seed
	cd e2e && ROX_ORIGIN=http://localhost:8080 ROX_BASE_PATH=$(BASE) ROX_LOAD_LATER=$(LATER) \
		npx playwright test --config playwright.load.config.ts n1-docs n3-stories

# on this machine, against the stack's Postgres (make up first); ports 8091 and 9092
run:
	set -a; . deploy/dev/compose.env; set +a; \
	ROX_DB_URL=postgresql://localhost:5432/roxpust ROX_BASE_PATH=$(BASE) ROX_PORT=8091 ROX_MANAGEMENT_PORT=9092 \
	cargo run --locked
