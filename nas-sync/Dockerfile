FROM rust:1.93-bookworm AS build
RUN apt-get update \
    && apt-get install -y --no-install-recommends rclone \
    && apt-get clean \
    && rustup component add rustfmt
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo fmt --check \
    && cargo test --locked -j 2 \
    && cargo build --release --locked -j 2

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends rclone ca-certificates curl \
    && apt-get clean
COPY --from=build /app/target/release/nas-sync /usr/local/bin/nas-sync
USER 1000:1000
ENTRYPOINT ["/usr/local/bin/nas-sync"]
