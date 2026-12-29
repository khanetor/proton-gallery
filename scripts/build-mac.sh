#!/bin/sh
# Builds dist/Proton gallery.app, with the helper inside. Needs only rustup and bun.
set -eu
cd "$(dirname "$0")/.."

app="dist/Proton gallery.app/Contents"
version=$(bun -p 'require("./package.json").version')

git submodule update --init
bun install --frozen-lockfile
# Homebrew's rustup does not put cargo on the PATH.
PATH="$(dirname "$(rustup which cargo)"):$PATH" cargo build --release --locked --manifest-path app/Cargo.toml

rm -rf dist
mkdir -p "$app/MacOS"
cp app/target/release/proton-gallery "$app/MacOS/"
bun build --compile helper/main.ts --outfile "$app/MacOS/gallery-helper"
cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>CFBundleName</key><string>Proton gallery</string>
    <key>CFBundleIdentifier</key><string>com.khanetor.proton-gallery</string>
    <key>CFBundleExecutable</key><string>proton-gallery</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
codesign --force --sign - "$app/MacOS/gallery-helper"
codesign --force --sign - "dist/Proton gallery.app"
echo "Built dist/Proton gallery.app"
