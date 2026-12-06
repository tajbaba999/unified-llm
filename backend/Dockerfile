# ---------- Build stage ----------
FROM rust:1-bookworm AS builder

WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
# Embedded into the binary by sqlx::migrate!() and applied on startup
COPY migrations ./migrations
RUN cargo build --release --locked -p ullm-api

# ---------- Runtime stage ----------
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y ca-certificates && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/ullm-api /usr/local/bin/ullm-api

EXPOSE 8000
CMD ["ullm-api"]
