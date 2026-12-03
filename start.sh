#!/bin/bash
set -e

echo "=========================================================="
echo "  🚀 Starting Matin CMS (Strapi Admin + Rust Unified Runtime)"
echo "=========================================================="

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# 1. Start Rust Engine
echo "[1/2] Launching Rust CMS Engine on port 8088..."
cd "$SCRIPT_DIR/server/cms-engine"
./target/release/cms-engine &
RUST_PID=$!

trap "kill $RUST_PID 2>/dev/null || true" EXIT

sleep 1

# 2. Serve the built Strapi Admin Panel (production bundle, no dev server)
echo "[2/2] Serving Strapi Admin Panel on http://localhost:1337..."
cd "$SCRIPT_DIR"
if [ ! -d "$SCRIPT_DIR/dist" ]; then
  echo "No dist/ found; building the production admin bundle..."
  pnpm build
fi
pnpm preview --port 1337 --host 0.0.0.0
