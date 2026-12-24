# syntax=docker/dockerfile:1.20
# The Allez server, with ffmpeg. Build it from the top of the repository:
#   docker build -f server/Dockerfile -t allez .

FROM rust:1-bookworm AS build
# The media engine's build uses Python.
RUN apt-get update && apt-get install -y --no-install-recommends python3 python3-pip python3-venv
ENV CARGO_INCREMENTAL=0
WORKDIR /src/server

# First the dependencies, with empty crates in place of ours: a change to our
# code then doesn't compile the media engine again.
COPY server/Cargo.toml server/Cargo.lock ./
COPY --parents server/crates/*/Cargo.toml /src/
RUN for crate in crates/*; do \
      mkdir "$crate/src" && touch "$crate/src/lib.rs"; \
      for bin in $(sed -n 's/^path = "\(src\/.*\.rs\)"/\1/p' "$crate/Cargo.toml"); do echo 'fn main() {}' > "$crate/$bin"; done; \
    done && \
    cargo build --release --locked -p allez-server && \
    rm -rf crates

COPY server/crates crates
COPY protocol /src/protocol
# Newer than the empty crates' build, so cargo compiles the real ones.
RUN find crates -name '*.rs' -exec touch {} + && \
    cargo build --release --locked -p allez-server && \
    strip target/release/allez

FROM debian:bookworm-slim
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates curl ffmpeg && \
    rm -rf /var/lib/apt/lists/* && \
    useradd --uid 10001 --home-dir /data --create-home allez && \
    install -d -o allez -g allez /var/lib/allez
COPY --from=build /src/server/target/release/allez /usr/local/bin/allez
COPY LICENSE NOTICE /usr/share/doc/allez/
USER allez
WORKDIR /data
# Where `allez dev` keeps its secret and recordings.
ENV ALLEZ_DEV_DIR=/data
VOLUME /data
EXPOSE 7880/tcp 40000-40001/udp
HEALTHCHECK --interval=10s --timeout=3s --start-period=5s CMD curl -fsS http://127.0.0.1:7880/healthz || exit 1
ENTRYPOINT ["allez"]
