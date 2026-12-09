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

FROM rust:1.95-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY src src
COPY migrations migrations
COPY api api
# the PDF export's fonts, built into the binary
COPY assets/fonts assets/fonts
# no rust-toolchain.toml here: the image's compiler is the pinned one, and rustup would download extras
# one job at a time: Typst's crates do not fit two at once in a 2 GiB build VM
RUN cargo build --release --locked --jobs 1

FROM debian:bookworm-slim
RUN useradd --system --uid 10001 roxpust
COPY --from=build /src/target/release/roxpust /usr/local/bin/roxpust
COPY --from=frontend /src/frontend/dist /app/static
ENV ROX_STATIC_DIR=/app/static ROX_REQUIRE_BUILD_INFO=true
USER roxpust
EXPOSE 8080 9090
ENTRYPOINT ["roxpust"]
