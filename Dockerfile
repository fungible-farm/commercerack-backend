# syntax=docker/dockerfile:1
# Single image: `commercerack serve | worker | migrate | bootstrap | openapi`.
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
# cargo features: `lambda` is for the AWS bundle, not for this image
ARG FEATURES=ssm,gif,webp
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target \
    cargo build --release --locked -p commercerack-server --no-default-features --features "$FEATURES" && cp target/release/commercerack-server /commercerack

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /commercerack /usr/local/bin/commercerack
# media default is ./var/media (not writable for nonroot at /); mount a volume or use s3:// in production
ENV CRK_BIND=0.0.0.0:8080 RUST_LOG=info CRK_MEDIA_STORE=file:///tmp/media
EXPOSE 8080
USER nonroot
ENTRYPOINT ["/usr/local/bin/commercerack"]
CMD ["serve"]
