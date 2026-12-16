# Use the bundled BuildKit frontend. An external syntax directive would
# contact Docker Hub even when using a mirror for both pinned base images.
ARG BASE_REGISTRY=docker.io
FROM ${BASE_REGISTRY}/library/rust:1.98-alpine@sha256:7cc1c22d77d9432f7fe012a70e6d3e555af54c2a6832700ed7d553f1769ae89f AS build
WORKDIR /app
RUN apk add --no-cache musl-dev
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
COPY integrations/ integrations/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo build --locked --release --bins && \
    mkdir /out && cp target/release/suprowire target/release/suprowire-server /out/

FROM ${BASE_REGISTRY}/library/alpine:3.23@sha256:469c9ea410b9215eaee7976ba6c0639039b444be8e5d638f7abbada189971eb2
COPY --from=build /out/ /usr/local/bin/
COPY LICENSE /usr/share/licenses/suprowire/LICENSE
ENV SUPROWIRE_DB=/data/suprowire.sqlite3 SUPROWIRE_STATE_DIR=/data/client-state
RUN mkdir /data && chown 10001:10001 /data && chmod 700 /data
USER 10001:10001
EXPOSE 8787
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
    CMD ["wget", "-q", "-T", "3", "-O", "/dev/null", "http://127.0.0.1:8787/health"]
ENTRYPOINT ["suprowire-server"]
CMD ["serve", "--host", "0.0.0.0"]
