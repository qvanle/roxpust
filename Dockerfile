# One image for any base path: the frontend is built with relative URLs and the server writes <base href> into each
# page, so ROX_BASE_PATH is set when the container starts (default /).

FROM node:22-alpine AS frontend
WORKDIR /src
COPY package.json package-lock.json ./
COPY frontend/package.json frontend/
RUN npm ci --workspace frontend --ignore-scripts
COPY api api
COPY frontend frontend
COPY helper/src/markdown.ts helper/src/markdown.ts
RUN npm --workspace frontend run build

FROM rust:1.100-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY src src
COPY migrations migrations
COPY api api
# the PDF export's fonts, built into the binary
COPY assets/fonts assets/fonts
# no rust-toolchain.toml here: the image's compiler is the pinned one, and rustup would download extras
# one job at a time: Typst's crates do not fit two at once in a 2 GiB build VM
ARG CARGO_JOBS=1
RUN cargo build --release --locked --jobs ${CARGO_JOBS}

FROM debian:bookworm-slim
# private CAs: mount a bundle or set SSL_CERT_FILE; the system store is trusted for OIDC, S3, Meilisearch and Postgres
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 roxpust
COPY --from=build /src/target/release/roxpust /usr/local/bin/roxpust
COPY --from=frontend /src/frontend/dist /app/static
ARG VERSION=0.1.0
ARG REVISION=unknown
LABEL org.opencontainers.image.title="roxpust" \
      org.opencontainers.image.description="A wiki and task tracker in one app" \
      org.opencontainers.image.source="https://github.com/qvanle/roxpust" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.revision="${REVISION}"
ENV ROX_STATIC_DIR=/app/static ROX_REQUIRE_BUILD_INFO=true
USER roxpust
EXPOSE 8080 9090
ENTRYPOINT ["roxpust"]
