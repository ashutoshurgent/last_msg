# ---------- Builder stage ----------
FROM rust:1.85-slim AS builder

WORKDIR /app

COPY . .

RUN cargo build --release

# ---------- Runtime stage ----------
FROM debian:bookworm-slim

WORKDIR /app

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/last_msg /app/last_msg
COPY messages.db /app/messages.db
CMD ["./last_msg"]