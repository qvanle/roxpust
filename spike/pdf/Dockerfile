FROM rust:1.95-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends chromium-headless-shell fonts-dejavu-core fonts-dejavu-extra poppler-utils && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/pdf-spike /usr/local/bin/pdf-spike
WORKDIR /work
