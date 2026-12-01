# syntax=docker/dockerfile:1

# Builder and runtime must share a Debian release, or the binary needs a newer glibc than runtime has.
FROM lukemathwalker/cargo-chef:latest-rust-1-bookworm AS chef
# Shared structs crate (Cargo path dep `../rust-common` resolves to /rust-common from WORKDIR /app), passed in as a named build context:
#   docker build --build-context nakusu-common=../rust-common -t nakusu-data-engine .
COPY --from=nakusu-common Cargo.toml /rust-common/Cargo.toml
COPY --from=nakusu-common src /rust-common/src
WORKDIR /app

FROM chef AS planner
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json

COPY . .
RUN cargo build --release

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -r -s /bin/false appuser

WORKDIR /app
COPY --from=builder /app/target/release/data-engine /app/server

USER appuser
ENV RUST_LOG=info
ENV SERVER_HOST=0.0.0.0
ENV SERVER_PORT=5001
EXPOSE 5001

CMD ["/app/server"]
