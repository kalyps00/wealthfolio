---
name: build-rpi
description: >-
  Builds and validates the linux/arm64 Docker image for Raspberry Pi 5
  deployment. Use when verifying ARM64/musl cross-compilation, testing changes
  to Cargo.toml/Dockerfile/compose.yml, or preparing a self-hosted Pi release.
---

# Build & Verify Raspberry Pi 5 (`linux/arm64`) Image

This fork is developed on `x86_64` Linux and deployed on a Raspberry Pi 5 via
the multi-stage `Dockerfile` (`node:24-alpine` frontend + `rust:1.99.1-alpine`
with `tonistiigi/xx` cross-compiling `wealthfolio-server` to
`aarch64-unknown-linux-musl` + `alpine:3.24` non-root runtime).

## 1. Pre-Build Checks

1. Ensure lockfiles are in sync — `Dockerfile` runs `pnpm install --frozen-lockfile` and `cargo ... --locked`:
   - Rust: `cargo check --locked -p wealthfolio-server`
   - Frontend: `pnpm build`
2. Confirm newly added Rust dependencies cross-compile cleanly to `aarch64-unknown-linux-musl` (prefer pure-Rust crates; avoid glibc-only or non-vendored C dependencies).
3. Verify any new persistent files or caches live under `/data` (`WF_DATA_DIR` / `WF_DB_PATH`) — `compose.yml` mounts the root filesystem `read_only: true` with a `64M` `/tmp` tmpfs and `512M` memory limit.

## 2. Build ARM64 Image via Docker Buildx

```bash
docker buildx build \
  --platform linux/arm64 \
  -t wealthfolio-custom:arm64 \
  .
```

To export a tarball for direct transfer to the Raspberry Pi (`docker load -i ...`):

```bash
docker buildx build \
  --platform linux/arm64 \
  -t wealthfolio-custom:arm64 \
  --output type=docker,dest=/tmp/wealthfolio-arm64.tar \
  .
```

## 3. Smoke Check (Local `amd64` Optional)

For a fast local runtime check on the laptop before building `arm64`, build for
`linux/amd64` and start the container against an isolated temporary directory
(never production data), then verify `GET http://127.0.0.1:8088/api/v1/healthz`
returns `ok`.
