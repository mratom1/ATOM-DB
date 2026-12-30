# Build from repository root: docker build -f deploy/Dockerfile -t atomdb:0.4.2-dev .
FROM rust:1.90-bookworm AS build
WORKDIR /src
RUN apt-get update && apt-get install -y --no-install-recommends cmake && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked --features server-pq --bin atomdb --bin atomdb-server

FROM debian:bookworm-slim
LABEL org.opencontainers.image.version="0.4.2"
RUN groupadd --gid 10001 atomdb && useradd --uid 10001 --gid 10001 --no-create-home --shell /usr/sbin/nologin atomdb \
    && mkdir /data && chown 10001:10001 /data
COPY --from=build /src/target/release/atomdb /usr/local/bin/atomdb
COPY --from=build /src/target/release/atomdb-server /usr/local/bin/atomdb-server
USER 10001:10001
WORKDIR /data
ENTRYPOINT ["/usr/local/bin/atomdb-server"]
CMD ["--help"]
