# syntax=docker/dockerfile:1

FROM rust:1-bookworm AS rust-builder
RUN rustup target add wasm32-unknown-unknown
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY berm ./berm
COPY crates ./crates
COPY fixtures ./fixtures
COPY services ./services
COPY skills ./skills
COPY benches/v8-cold-start ./benches/v8-cold-start

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/benches/v8-cold-start/berm-server/target \
    --mount=type=cache,target=/src/benches/v8-cold-start/berm-guest/target \
    cargo build --manifest-path benches/v8-cold-start/berm-server/Cargo.toml --release \
    && mkdir -p /out \
    && cp benches/v8-cold-start/berm-server/target/release/berm-cold-server /out/berm-cold-server \
    && /out/berm-cold-server --build benches/v8-cold-start/berm-guest --out /out/guest.wasm

FROM node:22-bookworm-slim AS runner
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl unzip procps \
    && rm -rf /var/lib/apt/lists/*

# Install Deno (native arch) and Cloudflare workerd (native arch via npm).
RUN curl -fsSL https://deno.land/install.sh | DENO_INSTALL=/usr/local sh \
    && npm install -g workerd \
    && npm cache clean --force

WORKDIR /bench
COPY --from=rust-builder /out/berm-cold-server /usr/local/bin/berm-cold-server
COPY --from=rust-builder /out/guest.wasm /bench/guest.wasm
COPY benches/v8-cold-start/handlers /bench/handlers
COPY benches/v8-cold-start/bench /bench/bench

ENV BERM_SERVER_BIN=/usr/local/bin/berm-cold-server
ENV BERM_WASM_PATH=/bench/guest.wasm
ENV RESULTS_DIR=/bench/results

ENTRYPOINT ["node", "/bench/bench/run.mjs"]
