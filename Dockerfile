# Multi-stage Dockerfile for Kon (Dioxus 0.7 Fullstack + Axum + SQLx)
FROM rust:1-trixie AS builder

ARG RUSTUP_MIRROR=https://rsproxy.cn
ARG CARGO_MIRROR_INDEX=sparse+https://mirrors.ustc.edu.cn/crates.io-index/
ARG DX_VERSION=0.7.10

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config libssl-dev curl ca-certificates build-essential binaryen \
    && rm -rf /var/lib/apt/lists/*

# Configure resilient Cargo mirror (override with --build-arg CARGO_MIRROR_INDEX="" to use crates.io directly)
RUN mkdir -p /usr/local/cargo && \
    if [ -n "${CARGO_MIRROR_INDEX}" ]; then \
      printf '[source.crates-io]\nreplace-with = "mirror"\n\n[source.mirror]\nregistry = "%s"\n\n[net]\nretry = 5\ngit-fetch-with-cli = true\n\n[http]\ntimeout = 180\nlow-speed-limit = 1\n' "${CARGO_MIRROR_INDEX}" > /usr/local/cargo/config.toml; \
    fi

# Install wasm32 target with automatic mirror fallback to avoid static.rust-lang.org timeouts
RUN set -e; \
    export RUSTUP_DOWNLOAD_TIMEOUT=180; \
    for server in "${RUSTUP_MIRROR}" "https://mirrors.tuna.tsinghua.edu.cn/rustup" "https://static.rust-lang.org"; do \
      [ -z "$server" ] && continue; \
      echo "Trying rustup target install from $server ..."; \
      if RUSTUP_DIST_SERVER="$server" RUSTUP_UPDATE_ROOT="$server/rustup" rustup target add wasm32-unknown-unknown; then \
        break; \
      fi; \
    done; \
    rustup target list --installed | grep -q wasm32-unknown-unknown

# Install prebuilt Dioxus CLI (verified with `dx --version`; falls back to cargo install if incompatible)
RUN set -e; \
    ARCH="$(uname -m)"; \
    case "$ARCH" in \
      x86_64)  TRIPLE="x86_64-unknown-linux-gnu" ;; \
      aarch64) TRIPLE="aarch64-unknown-linux-gnu" ;; \
      *)       TRIPLE="" ;; \
    esac; \
    INSTALLED=0; \
    if [ -n "$TRIPLE" ] && curl -fsSL --retry 3 --max-time 120 \
      "https://github.com/DioxusLabs/dioxus/releases/download/v${DX_VERSION}/dx-${TRIPLE}.tar.gz" \
      -o /tmp/dx.tar.gz; then \
      tar -xzf /tmp/dx.tar.gz -C /tmp && \
      DX_BIN="$(find /tmp -maxdepth 3 -type f -name dx | head -n 1)" && \
      if [ -n "$DX_BIN" ] && install -m 0755 "$DX_BIN" /usr/local/bin/dx && /usr/local/bin/dx --version; then \
        INSTALLED=1; \
      else \
        rm -f /usr/local/bin/dx; \
      fi; \
      rm -rf /tmp/dx.tar.gz; \
    fi; \
    if [ "$INSTALLED" -ne 1 ]; then \
      cargo install dioxus-cli --version "${DX_VERSION}" --locked; \
    fi; \
    dx --version

WORKDIR /app
COPY Cargo.toml Cargo.lock Dioxus.toml ./
COPY crates ./crates

# Pre-fetch all locked crates before invoking dx so `dx`'s internal `cargo metadata`
# completes instantaneously instead of hitting dx's 200s metadata timeout on a cold cache.
RUN cargo fetch --locked && \
    cargo fetch --locked --target wasm32-unknown-unknown

# Build fullstack release bundle, then post-strip & wasm-opt the final artifacts
RUN dx build --release --package neurovault-app --platform web --locked && \
    for wf in /app/target/dx/neurovault-app/release/web/public/wasm/*.wasm; do \
      if [ -f "$wf" ]; then \
        echo "Optimizing $wf ($(du -h "$wf" | cut -f1)) ..."; \
        wasm-opt -Oz --strip-debug --strip-producers --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext "$wf" -o "${wf}.opt" && mv "${wf}.opt" "$wf"; \
        echo "Optimized $wf -> $(du -h "$wf" | cut -f1)"; \
      fi; \
    done && \
    strip --strip-unneeded /app/target/dx/neurovault-app/release/web/server || true && \
    test -x /app/target/dx/neurovault-app/release/web/server

FROM debian:trixie-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates libssl3 sqlite3 \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /app/target/dx/neurovault-app/release/web /app

ENV PORT=8080
ENV IP=0.0.0.0
ENV DATABASE_URL=sqlite:///data/neurovault.db?mode=rwc
ENV RUST_LOG=neurovault=info,tower_http=info

RUN mkdir -p /data
VOLUME ["/data"]
EXPOSE 8080

CMD ["./server"]
