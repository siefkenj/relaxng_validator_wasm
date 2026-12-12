#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> Fetching git submodules"
git submodule update --init --recursive

echo "==> Adding wasm32 Rust target"
rustup target add wasm32-unknown-unknown

echo "==> Installing wasm-pack"
if ! command -v wasm-pack >/dev/null 2>&1; then
    # wasm-pack, pinned and checked against the release's published SHA-256 digests, rather than piping the old
    # rustwasm.github.io installer into sh. To upgrade, change the version and both digests
    # (https://api.github.com/repos/wasm-bindgen/wasm-pack/releases/tags/vX.Y.Z lists them).
    WASM_PACK_VERSION=0.15.1
    case "$(uname -m)" in
        x86_64) wasm_pack_sha256=410101009739b9d01c7d5affaaad6e9c9a24b4cba6791a4805db8e89b9bf7af2 ;;
        aarch64) wasm_pack_sha256=7004853c7925ae1984033b5f25866ec604bbc921ef956d5e6c5595bc5af6d30c ;;
        *) echo "no wasm-pack build for $(uname -m)" >&2; exit 1 ;;
    esac
    wasm_pack_name="wasm-pack-v$WASM_PACK_VERSION-$(uname -m)-unknown-linux-musl"
    wasm_pack_tmp="$(mktemp -d)"
    curl -fsSL -o "$wasm_pack_tmp/wasm-pack.tar.gz" \
        "https://github.com/wasm-bindgen/wasm-pack/releases/download/v$WASM_PACK_VERSION/$wasm_pack_name.tar.gz"
    echo "$wasm_pack_sha256  $wasm_pack_tmp/wasm-pack.tar.gz" | sha256sum -c -
    tar -xzf "$wasm_pack_tmp/wasm-pack.tar.gz" -C "$wasm_pack_tmp"
    # Next to rustup and cargo, where wasm-pack's own installer put it.
    install -m 755 "$wasm_pack_tmp/$wasm_pack_name/wasm-pack" "$(dirname "$(command -v rustup)")/wasm-pack"
    rm -rf "$wasm_pack_tmp"
    wasm-pack --version
fi

echo "==> Installing zip (needed for CI-equivalent packaging step) and vim"
sudo apt-get update -y
sudo apt-get install -y zip vim

echo "==> Setting vim as the default git editor"
git config --global core.editor vim

echo "==> Installing npm dependencies"
npm ci

echo "==> Creating Python virtual environment"
python3 -m venv .venv
.venv/bin/pip install --upgrade pip
.venv/bin/pip install maturin pytest

echo "==> Building Python extension in place"
.venv/bin/maturin develop || true

echo "==> Dev container setup complete"
