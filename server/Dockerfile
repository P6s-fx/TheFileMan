# p6-updates: a static binary on an empty image, run as an unprivileged user.
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock rustfmt.toml ./
COPY src ./src
RUN cargo build --release --locked \
 && mkdir -p /out/data \
 && cp target/release/p6-updates /out/

FROM scratch
COPY --from=build /out/p6-updates /p6-updates
COPY --from=build --chown=65534:65534 /out/data /data
USER 65534:65534
ENV P6U_DB=/data/releases.db \
    P6U_BIND=0.0.0.0:8080
EXPOSE 8080
VOLUME /data
HEALTHCHECK --interval=30s --timeout=5s --retries=3 CMD ["/p6-updates", "healthcheck"]
ENTRYPOINT ["/p6-updates"]
