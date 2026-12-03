# syntax=docker/dockerfile:1

FROM rust:1.91.1-bookworm AS builder
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY bindings ./bindings
COPY src ./src
RUN cargo build --release --locked --bin wayside \
    && strip target/release/wayside

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 65532 wayside \
    && useradd --uid 65532 --gid 65532 --no-create-home --shell /usr/sbin/nologin wayside \
    && mkdir /work \
    && chown 65532:65532 /work
COPY --from=builder /build/target/release/wayside /usr/local/bin/wayside
LABEL org.opencontainers.image.title="wayside" \
      org.opencontainers.image.description="Checkpointing for agent sessions" \
      org.opencontainers.image.source="https://github.com/david-engelmann/wayside" \
      org.opencontainers.image.licenses="MIT"
USER 65532:65532
WORKDIR /work
ENTRYPOINT ["wayside"]
