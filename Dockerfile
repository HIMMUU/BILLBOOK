# syntax=docker/dockerfile:1

FROM rust:1-bookworm AS builder
WORKDIR /app

# Cache dependency compilation separately from application source changes.
COPY Cargo.toml Cargo.lock ./
COPY apps/api/Cargo.toml apps/api/Cargo.toml
RUN mkdir -p apps/api/src && printf 'fn main() {}\n' > apps/api/src/main.rs
RUN cargo build --release -p api && rm -rf apps/api/src

# Build the real API binary with embedded SQLx migrations.
COPY apps/api/src apps/api/src
COPY apps/api/migrations apps/api/migrations
RUN touch apps/api/src/main.rs && cargo build --release -p api

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --uid 10001 billbook

COPY --from=builder /app/target/release/api /usr/local/bin/api

USER billbook
ENV PORT=3000
EXPOSE 3000

HEALTHCHECK --interval=15s --timeout=5s --start-period=20s --retries=3 \
    CMD ["/usr/local/bin/api", "--healthcheck"]

CMD ["/usr/local/bin/api"]
