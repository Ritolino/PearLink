FROM rust:1-slim-bookworm AS builder
WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY server/Cargo.toml server/Cargo.toml
COPY src/ src/
COPY server/src/ server/src/
COPY build.rs ./
COPY resources/ resources/
COPY assets/ assets/

RUN cargo build --release -p pearlink-server

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=builder /app/target/release/pearlink-server /usr/local/bin/pearlink-server

ENV PEARLINK_PORT=8787
ENV PEARLINK_TTL_SECS=300
ENV PEARLINK_MAX_ROOMS=256
ENV PEARLINK_MAX_CONNECTIONS=10
ENV PEARLINK_TRUST_CLOUDFLARE=true
ENV PEARLINK_MAX_FAILED_ATTEMPTS=3
ENV PEARLINK_STUN_ENABLED=false
ENV PEARLINK_STUN_PORT=3478
ENV PEARLINK_LOG=false
ENV PEARLINK_DASHBOARD=false
ENV PEARLINK_USER_MANAGEMENT=false
ENV PEARLINK_AUTO_SUSPEND_MULTI_IP=false
ENV PEARLINK_ADMIN_PORT=8788
ENV PEARLINK_LOG_RETENTION_DAYS=7
ENV PEARLINK_DATA_DIR=/data

EXPOSE 8787/tcp
EXPOSE 8788/tcp
EXPOSE 3478/udp

ENTRYPOINT ["/usr/local/bin/pearlink-server"]
