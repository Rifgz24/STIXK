# Multi-stage Dockerfile for STIXK Server (Axum API + Leptos WASM Web UI + FFmpeg for WA->TG animated WebM)

FROM rust:1-bookworm AS builder
WORKDIR /src

RUN rustup target add wasm32-unknown-unknown && \
    curl -sSL https://github.com/trunk-rs/trunk/releases/download/v0.22.3/trunk-x86_64-unknown-linux-gnu.tar.gz | tar -xz -C /usr/local/bin

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY assets ./assets
COPY web ./web

RUN cd web && trunk build --release
RUN cargo build --release -p stixk-server

FROM debian:bookworm-slim
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates ffmpeg && \
    rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /src/target/release/stixk-server /usr/local/bin/stixk-server
COPY --from=builder /src/web/dist /app/web/dist
COPY --from=builder /src/assets /app/assets

ENV HOST=0.0.0.0
ENV PORT=3000
ENV STIXK_WEB_DIR=/app/web/dist
EXPOSE 3000

CMD ["stixk-server"]
