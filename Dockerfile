# syntax=docker/dockerfile:1
# Single image: `commercerack serve | worker | migrate | bootstrap | openapi`.
FROM rust:1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
# cargo features: `lambda` is for the AWS bundle, not for this image
ARG FEATURES=ssm,gif,webp
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target \
    cargo build --release --locked -p commercerack-server --no-default-features --features "$FEATURES" && cp target/release/commercerack-server /commercerack

FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f
COPY --from=build /commercerack /usr/local/bin/commercerack
# media default is ./var/media (not writable for nonroot at /); mount a volume or use s3:// in production
ENV CRK_BIND=0.0.0.0:8080 RUST_LOG=info CRK_MEDIA_STORE=file:///tmp/media
EXPOSE 8080
USER nonroot
ENTRYPOINT ["/usr/local/bin/commercerack"]
CMD ["serve"]
