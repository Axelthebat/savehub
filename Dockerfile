# syntax=docker/dockerfile:1

FROM rust:1-slim-bookworm AS builder

WORKDIR /usr/src/savehub

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    && rm -rf /var/lib/apt/lists/*

# Cache de dependências
COPY Cargo.toml Cargo.lock* ./
RUN mkdir -p src && printf 'fn main() {}\n' > src/main.rs
RUN cargo build --release --locked 2>/dev/null || cargo build --release
RUN rm -rf src target/release/savehub target/release/deps/savehub*

# Código real + migrations + templates (Askama compila templates em build-time)
COPY src ./src
COPY migrations ./migrations
COPY templates ./templates
COPY static ./static
COPY build.rs ./

RUN touch src/main.rs && cargo build --release --locked

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 savehub \
    && useradd --system --uid 10001 --gid savehub --create-home --shell /sbin/nologin savehub \
    && mkdir -p /data/saves /data/images \
    && chown -R savehub:savehub /data

WORKDIR /app

COPY --from=builder /usr/src/savehub/target/release/savehub /usr/local/bin/savehub
COPY --from=builder /usr/src/savehub/static /app/static

USER savehub

ENV BIND_ADDR=0.0.0.0:3000 \
    DATA_DIR=/data \
    STATIC_DIR=/app/static

VOLUME ["/data"]
EXPOSE 3000

HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD curl -fsS http://127.0.0.1:3000/health >/dev/null || exit 1

ENTRYPOINT ["/usr/local/bin/savehub"]
