# ---------- Build stage ----------
FROM rust:1.83-slim AS builder
WORKDIR /app
COPY . .
RUN cargo build --release

# ---------- Runtime stage ----------
FROM debian:bookworm-slim
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates     && rm -rf /var/lib/apt/lists/*
COPY --from=builder /app/target/release/last_msg /usr/local/bin/last_msg
EXPOSE 3000
# The platform assigns the port via the PORT env var
CMD ["last_msg"]