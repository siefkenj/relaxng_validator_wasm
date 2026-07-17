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
    curl https://rustwasm.github.io/wasm-pack/installer/init.sh -sSf | sh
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
