#!/bin/bash
# Builds "Crate Explorer.app" on a Mac.
#
#   bash build-mac.sh              build for this Mac
#   bash build-mac.sh --universal  build for Apple silicon and Intel Macs together
#   bash build-mac.sh --open       build, then start it
set -euo pipefail
cd "$(dirname "$0")"

universal=no
start=no
for option in "$@"; do
  case "$option" in
    --universal) universal=yes ;;
    --open) start=yes ;;
    *) echo "Unknown option: $option"; exit 1 ;;
  esac
done

if [[ "$(uname)" != Darwin ]]; then
  echo "This script makes a Mac app, so it has to run on a Mac."
  echo "On other systems use: cargo run --release"
  exit 1
fi
if ! xcode-select -p >/dev/null 2>&1; then
  echo "Apple's command line tools are needed. Install them with:"
  echo "  xcode-select --install"
  exit 1
fi
# A new Rust installation is not on the PATH until the terminal is restarted.
if ! command -v cargo >/dev/null && [[ -f "$HOME/.cargo/env" ]]; then
  source "$HOME/.cargo/env"
fi
if ! command -v cargo >/dev/null; then
  echo "Rust is needed. Install it from https://rustup.rs and run this again."
  exit 1
fi

export MACOSX_DEPLOYMENT_TARGET=12.0
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app="dist/Crate Explorer.app"

echo "Building. The first time takes several minutes."
if [[ $universal == yes ]]; then
  rustup target add aarch64-apple-darwin x86_64-apple-darwin
  cargo build --release --locked --target aarch64-apple-darwin
  cargo build --release --locked --target x86_64-apple-darwin
else
  cargo build --release --locked
fi

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
if [[ $universal == yes ]]; then
  lipo -create -output "$app/Contents/MacOS/crate-explorer" \
    target/aarch64-apple-darwin/release/crate-explorer \
    target/x86_64-apple-darwin/release/crate-explorer
else
  cp target/release/crate-explorer "$app/Contents/MacOS/"
fi
cp assets/icon.icns "$app/Contents/Resources/"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Crate Explorer</string>
  <key>CFBundleDisplayName</key><string>Crate Explorer</string>
  <key>CFBundleIdentifier</key><string>org.example.crate-explorer</string>
  <key>CFBundleExecutable</key><string>crate-explorer</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.education</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST

# Signs it for use on this Mac only. Sharing it without warnings needs an Apple developer account.
codesign --force --sign - "$app"

echo "Done: $app"
echo "Drag it to your Applications folder, or start it with: open \"$app\""
if [[ $start == yes ]]; then
  open "$app"
fi
