#!/bin/sh
# Runs inside the container: copies the project from /src (read-only), builds it, and puts
# the .deb and AppImage in /out.
set -eu
mkdir -p /build/app
cd /src
tar --exclude=./node_modules --exclude=./src-tauri/target --exclude=./.git -cf - . | tar -xf - -C /build/app
cd /build/app
npm ci --no-audit --no-fund
npx tauri build --bundles deb,appimage
mkdir -p /out
cp src-tauri/target/release/bundle/deb/*.deb src-tauri/target/release/bundle/appimage/*.AppImage /out/
ls -la /out
