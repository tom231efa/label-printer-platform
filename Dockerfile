FROM node:26-bookworm-slim@sha256:0042e17d232a87a2cd485be1da7900fca4d10a4ad11b29e9285da1d2e54798c9 AS frontend-builder
WORKDIR /app/frontend/color-editor
RUN npm install -g --ignore-scripts pnpm@12.23.0
COPY frontend/color-editor/package.json frontend/color-editor/pnpm-lock.yaml frontend/color-editor/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile --ignore-scripts
COPY frontend/color-editor/tsconfig.json frontend/color-editor/vite.config.ts ./
COPY frontend/color-editor/src ./src
# The editor build reuses the plain web modules through the @mono alias (../../web).
COPY web /app/web
RUN pnpm build

FROM rust:1-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94 AS agent-builder
RUN dpkg --add-architecture arm64 \
    && apt-get update \
    && apt-get install -y --no-install-recommends \
        musl-tools \
        musl-dev:arm64 \
        clang \
        lld \
        llvm \
        gcc-mingw-w64-x86-64-win32 \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add \
        x86_64-unknown-linux-musl \
        aarch64-unknown-linux-musl \
        x86_64-pc-windows-gnu
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN mkdir -p src && printf 'fn main() {}\n' > src/main.rs && : > src/lib.rs
RUN cargo fetch --locked
COPY LICENSE THIRD-PARTY-NOTICES.txt ./
RUN CC_x86_64_unknown_linux_musl=musl-gcc \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C linker=rust-lld -C link-self-contained=yes -C target-feature=+crt-static" \
    cargo build --offline --locked --release --target x86_64-unknown-linux-musl -p lp-agent
RUN CC_aarch64_unknown_linux_musl=clang \
    AR_aarch64_unknown_linux_musl=llvm-ar \
    CFLAGS_aarch64_unknown_linux_musl="--target=aarch64-unknown-linux-musl -isystem /usr/include/aarch64-linux-musl" \
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C linker=rust-lld -C link-self-contained=yes -C target-feature=+crt-static" \
    cargo build --offline --locked --release --target aarch64-unknown-linux-musl -p lp-agent
RUN CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-win32 \
    AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar \
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc-win32 \
    cargo build --offline --locked --release --target x86_64-pc-windows-gnu -p lp-agent
RUN mkdir -p /out \
    && install -m 0755 target/x86_64-unknown-linux-musl/release/lp-agent /out/lp-agent-linux-x86_64 \
    && install -m 0755 target/aarch64-unknown-linux-musl/release/lp-agent /out/lp-agent-linux-aarch64 \
    && install -m 0644 target/x86_64-pc-windows-gnu/release/lp-agent.exe /out/lp-agent-windows-x86_64.exe \
    && install -m 0644 LICENSE /out/LICENSE \
    && install -m 0644 THIRD-PARTY-NOTICES.txt /out/THIRD-PARTY-NOTICES.txt \
    && (cd /out && sha256sum lp-agent-linux-x86_64 lp-agent-linux-aarch64 lp-agent-windows-x86_64.exe LICENSE THIRD-PARTY-NOTICES.txt > SHA256SUMS) \
    && chmod 0644 /out/SHA256SUMS \
    && install -m 0755 crates/lp-agent/deploy/install.sh /out/install.sh \
    && install -m 0644 crates/lp-agent/deploy/install.ps1 /out/install.ps1

FROM rust:1-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94 AS builder
WORKDIR /app
COPY Cargo.toml Cargo.lock build.rs LICENSE THIRD-PARTY-NOTICES.txt ./
COPY src ./src
COPY crates ./crates
COPY web ./web
COPY --from=frontend-builder /app/frontend/color-editor/dist ./frontend/color-editor/dist
ENV LP_REQUIRE_COLOR_EDITOR=1
RUN cargo build --locked --release -p label-printer-platform

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
ARG APP_VERSION=0.5.0-beta.1
LABEL org.opencontainers.image.title="label-printer-platform" \
      org.opencontainers.image.version="${APP_VERSION}" \
      org.opencontainers.image.licenses="MIT"
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 printer \
    && useradd --uid 10001 --gid printer --no-create-home printer \
    && mkdir /data && chown printer:printer /data
COPY --from=builder /app/target/release/label-printer-platform /usr/local/bin/label-printer-platform
COPY --from=agent-builder /out /opt/lp-agent
COPY LICENSE THIRD-PARTY-LICENSES.md THIRD-PARTY-NOTICES.txt /usr/share/doc/label-printer-platform/
USER printer
ENV LP_LISTEN=0.0.0.0:8080 LP_DATABASE=/data/platform.db LP_ADMIN_TOKEN_FILE=/run/secrets/admin_token
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=3s --start-period=15s CMD curl --fail --silent http://127.0.0.1:8080/healthz || exit 1
ENTRYPOINT ["/usr/local/bin/label-printer-platform"]
