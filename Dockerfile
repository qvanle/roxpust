# the path the app is served under; the frontend is built for it, and the server checks that they agree
ARG ROX_BASE_PATH=/pma

FROM node:22-alpine AS frontend
ARG ROX_BASE_PATH
WORKDIR /src
COPY package.json package-lock.json ./
COPY frontend/package.json frontend/
RUN npm ci --workspace frontend --ignore-scripts
COPY api api
COPY frontend frontend
COPY helper/src/markdown.ts helper/src/markdown.ts
RUN ROX_BASE_PATH=$ROX_BASE_PATH npm --workspace frontend run build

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
ARG ROX_BASE_PATH
RUN useradd --system --uid 10001 roxpust
COPY --from=build /src/target/release/roxpust /usr/local/bin/roxpust
COPY --from=frontend /src/frontend/dist /app/static
ENV ROX_BASE_PATH=$ROX_BASE_PATH ROX_STATIC_DIR=/app/static ROX_REQUIRE_BUILD_INFO=true
USER roxpust
EXPOSE 8080 9090
ENTRYPOINT ["roxpust"]
