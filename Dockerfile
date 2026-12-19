# Multi-stage Dockerfile for DeskLink Signaling Server
FROM rust:1.83-bookworm AS builder

WORKDIR /app

# Copy workspace manifests and server/common crates only
COPY Cargo.toml Cargo.lock ./
COPY common ./common
COPY server ./server

# Exclude GUI client crate from workspace so Linux server builds cleanly without Windows/GUI deps
RUN sed -i '/"client",/d' Cargo.toml

RUN cargo build -p server --release

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/server /usr/local/bin/desklink-server

ENV DESKLINK_BIND=0.0.0.0:9000
ENV RUST_LOG=info

EXPOSE 9000

CMD ["/usr/local/bin/desklink-server"]
