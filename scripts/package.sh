#!/bin/sh
# Builds the viewer and the backend into one zip that runs without Node or Rust.
set -eu
cd "$(dirname "$0")/.."
frontend=${FRONTEND_DIR:-../strataiq-frontend}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name=strataiq-$version-$(uname -s | tr '[:upper:]' '[:lower:]')-$(uname -m)

(cd "$frontend" && npm run build)
cargo build --release --locked

rm -rf "dist/$name" "dist/$name.zip"
mkdir -p "dist/$name"
cp target/release/strataiq-backend "dist/$name/strataiq"
cp -R "$frontend/out" "dist/$name/web"
cp labour.example.csv "dist/$name/"
cat > "dist/$name/README.txt" <<TEXT
StrataIQ $version

1. Run "strataiq" in this folder.
2. Open http://127.0.0.1:4000 in Chrome.

Models stay on this computer. To get time estimates, copy labour.example.csv
to labour.csv in this folder and fill in the worker-days and source columns.
TEXT
(cd dist && zip -qr "$name.zip" "$name")
echo "dist/$name.zip"
