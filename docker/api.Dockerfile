FROM rust:1.100-slim AS builder

WORKDIR /app

RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

RUN cargo build --release -p mangez-server -p mangez-agent

ARG TARGETARCH
RUN case "$TARGETARCH" in \
        arm64) AGENT_ARCH=aarch64 ;; \
        *) AGENT_ARCH=x86_64 ;; \
    esac \
    && mkdir -p /out/agent-bin \
    && cp /app/target/release/mangez-agent "/out/agent-bin/mangez-agent-linux-${AGENT_ARCH}"

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --uid 10001 mangez

COPY --from=builder /app/target/release/mangez-server /usr/local/bin/mangez-server
COPY --from=builder /out/agent-bin /opt/mangez/agent-bin

ENV AGENT_BINARY_DIR=/opt/mangez/agent-bin

USER mangez
EXPOSE 8080

ENTRYPOINT ["mangez-server"]
