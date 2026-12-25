# Build on glibc 2.31, independently of the distribution running Docker.
FROM ubuntu:20.04 AS build
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    build-essential ca-certificates desktop-file-utils pkg-config python3 \
    libfontconfig1-dev libssl-dev libvulkan-dev libwayland-dev libxcb1-dev libxkbcommon-x11-dev \
    && rm -rf /var/lib/apt/lists/*

COPY --from=goreleaser/nfpm:v2.49.2@sha256:e99e1949b642d2062086ad5d26e83259ff063ee5e05d7dfec2d031af6d3e9c61 /usr/bin/nfpm /usr/local/bin/nfpm
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:$PATH
COPY --from=rust:slim-bookworm /usr/local/rustup /usr/local/rustup
COPY --from=rust:slim-bookworm /usr/local/cargo /usr/local/cargo
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY src src
COPY packaging packaging
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target/release \
    python3 packaging/package.py && bash packaging/linux/test-install.sh target/dist

FROM scratch
COPY --from=build /src/target/dist/ /
