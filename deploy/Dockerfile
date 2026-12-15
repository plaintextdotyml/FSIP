# fsip-serverd: one program for single servers, multiple instances and Kubernetes.
#
# Build from the repository root:
#   docker build -f deploy/Dockerfile -t fsip-serverd .
# Slimmer (single server only, without Postgres/Redis/S3):
#   docker build -f deploy/Dockerfile --build-arg FEATURES=sqlite,acme -t fsip-serverd:single .
#
# Runtime: distroless (glibc, CA certificates, no shell), user 65532 (nonroot);
# the file system may be read-only, only /var/lib/fsip is written.
# Settings: file at /etc/fsip/fsip-serverd.toml and/or FSIP_… variables.

ARG RUST_VERSION=1
FROM rust:${RUST_VERSION}-bookworm AS build
ARG FEATURES=full
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY apps/client/core ./apps/client/core
COPY examples ./examples
COPY deploy/keycloak ./deploy/keycloak
COPY deploy/seed.example.json deploy/fsip-serverd.example.toml ./deploy/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p fsip-serverd --features "${FEATURES}" \
 && install -D -m 0755 target/release/fsip-serverd /out/fsip-serverd \
 && mkdir -p /out/var/lib/fsip /out/etc/fsip

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /out/fsip-serverd /usr/local/bin/fsip-serverd
COPY --from=build --chown=65532:65532 /out/var/lib/fsip /var/lib/fsip
USER 65532:65532
WORKDIR /var/lib/fsip
VOLUME ["/var/lib/fsip"]
# 8080: store (HTTP/1.1 + h2c; TLS at the load balancer/ingress), 9090: /metrics, /livez, /readyz
EXPOSE 8080 9090
# Configuration: --config /etc/fsip/fsip-serverd.toml (volume/ConfigMap) or FSIP_… variables only.
ENV FSIP_LOG__FORMAT=json
HEALTHCHECK --interval=15s --timeout=3s --start-period=10s \
  CMD ["/usr/local/bin/fsip-serverd", "status"]
ENTRYPOINT ["/usr/local/bin/fsip-serverd"]
CMD ["run"]
