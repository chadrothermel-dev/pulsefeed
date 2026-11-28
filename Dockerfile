# Stage 1: Build React + TypeScript UI
FROM node:22-alpine AS frontend-builder
WORKDIR /app/frontend
COPY frontend/package*.json ./
RUN npm ci
COPY frontend/ ./
RUN npm run build

# Stage 2: Build optimized Rust binary (with bundled SQLite FTS5)
FROM rust:1-bookworm AS backend-builder
WORKDIR /app/backend
COPY backend/Cargo.toml backend/Cargo.lock ./
COPY backend/src ./src
RUN cargo build --release

# Stage 3: Hardened minimal non-root production runtime image (CIS Docker 4.1)
FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -u 10001 -m -s /usr/sbin/nologin pulsefeed \
    && mkdir -p /app /data \
    && chown -R pulsefeed:pulsefeed /app /data

WORKDIR /app
COPY --from=backend-builder --chown=pulsefeed:pulsefeed /app/backend/target/release/pulsefeed /app/pulsefeed
COPY --from=frontend-builder --chown=pulsefeed:pulsefeed /app/frontend/dist /app/dist

USER pulsefeed
VOLUME ["/data"]

ENV PULSEFEED_EDITION=enterprise
ENV PULSEFEED_HOST=0.0.0.0
ENV PULSEFEED_PORT=8080
ENV PULSEFEED_DB=/data/pulsefeed.db
ENV PULSEFEED_STATIC_DIR=/app/dist

EXPOSE 8080
CMD ["/app/pulsefeed"]
