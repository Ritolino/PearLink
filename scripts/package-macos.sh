#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export PATH="$HOME/.cargo/bin:$PATH"

VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n 1)"
if [[ -z "$VERSION" ]]; then
  echo "Error: unable to read version from Cargo.toml" >&2
  exit 1
fi

OUT_DIR="${1:-dist}"
mkdir -p "$OUT_DIR"

echo "==> Building Rust core (aarch64-apple-darwin, ffi)..."
export MACOSX_DEPLOYMENT_TARGET="26.0"
RUSTFLAGS="--remap-path-prefix=$HOME=/home --remap-path-prefix=$ROOT=/src" \
  cargo build --release --lib --no-default-features --features ffi --target aarch64-apple-darwin

RUST_LIB="target/aarch64-apple-darwin/release/libpearlink.a"
if [[ ! -f "$RUST_LIB" ]]; then
  echo "Error: static library not found at $RUST_LIB" >&2
  exit 1
fi

APP_BUNDLE="$OUT_DIR/PearLink.app"
CONTENTS="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS/MacOS"
RES_DIR="$CONTENTS/Resources"

rm -rf "$APP_BUNDLE"
mkdir -p "$MACOS_DIR" "$RES_DIR"

echo "==> Compiling SwiftUI macOS 26+ app..."
SWIFT_FILES=()
while IFS= read -r -d '' f; do
  SWIFT_FILES+=("$f")
done < <(find macos/Sources -name '*.swift' -print0 | sort -z)

swiftc -O -parse-as-library \
  -swift-version 6 \
  -target arm64-apple-macosx26.0 \
  -debug-prefix-map "$ROOT=/src" \
  -file-prefix-map "$HOME=/home" \
  -I macos/CBridge \
  -Xcc -fmodule-map-file=macos/CBridge/module.modulemap \
  -Xcc -ffile-prefix-map="$ROOT=/src" \
  -Xcc -ffile-prefix-map="$HOME=/home" \
  "${SWIFT_FILES[@]}" \
  "$RUST_LIB" \
  -framework SwiftUI \
  -framework AppKit \
  -framework Foundation \
  -framework Security \
  -framework UniformTypeIdentifiers \
  -o "$MACOS_DIR/PearLink"

strip -x "$MACOS_DIR/PearLink"
chmod +x "$MACOS_DIR/PearLink"

echo "==> Zero-PII binary check..."
if strings "$MACOS_DIR/PearLink" | grep -Eq '/Users/(runner|distiller)|/Users/[^[:space:]]+'; then
  if strings "$MACOS_DIR/PearLink" | grep -E '/Users/' | grep -Ev '/Users/(runner|distiller)' | head -n 5; then
    echo "ERROR: Local /Users/ path found in compiled PearLink binary!" >&2
    exit 1
  fi
fi

cp resources/pearlink.icns "$RES_DIR/pearlink.icns"
cp assets/pearlink-icon.png "$RES_DIR/pearlink-icon.png"
sed "s/__VERSION__/$VERSION/g" resources/Info.plist > "$CONTENTS/Info.plist"

echo "==> Signing bundle (ad-hoc)..."
codesign --force --deep --sign - "$APP_BUNDLE"
codesign --verify --deep --strict --verbose=2 "$APP_BUNDLE"

ZIP_NAME="PearLink-v${VERSION}-macOS.zip"
ZIP_PATH="$OUT_DIR/$ZIP_NAME"
rm -f "$ZIP_PATH"

echo "==> Archiving $ZIP_PATH..."
COPYFILE_DISABLE=1 ditto --norsrc -c -k --keepParent "$APP_BUNDLE" "$ZIP_PATH"

ZIP_HASH="$(shasum -a 256 "$ZIP_PATH" | awk '{print $1}')"
BIN_HASH="$(shasum -a 256 "$MACOS_DIR/PearLink" | awk '{print $1}')"

cat > "$OUT_DIR/SHA256SUMS.txt" <<EOF
$ZIP_HASH  $ZIP_NAME
$BIN_HASH  PearLink.app/Contents/MacOS/PearLink
EOF

echo "==> Done!"
ls -lh "$MACOS_DIR/PearLink" "$ZIP_PATH"
echo "ZIP SHA-256: $ZIP_HASH"
echo "BIN SHA-256: $BIN_HASH"
