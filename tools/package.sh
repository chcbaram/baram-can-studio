#!/usr/bin/env bash
# 배포 묶음 만들기 (릴리스 CI 와 손으로 같이 쓴다). dist/ 에 놓는다.
#
#   tools/package.sh macos     # baram-can-studio-<판>-macos.zip   (.app, Apple Silicon + Intel 한 파일)
#   tools/package.sh windows   # baram-can-studio-<판>-windows-x64.zip
#   tools/package.sh linux     # baram-can-studio-<판>-linux-x64.tar.gz
#
# 판은 Cargo.toml 의 workspace.package.version. macOS 는 x86_64-apple-darwin 타깃이 있으면 두 CPU 를 합친다
# (없으면 지금 CPU 만). 서명 · 공증은 하지 않는다 (처음 열 때 오른쪽 클릭 > 열기, 사용 설명서 1 절).
set -euo pipefail

cd "$(dirname "$0")/.."
NAME=baram-can-studio
VER=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
OS=${1:?macos | windows | linux}
DIST=dist
mkdir -p "$DIST"

case "$OS" in
macos)
    targets=(aarch64-apple-darwin)
    if rustup target list --installed | grep -q x86_64-apple-darwin; then targets+=(x86_64-apple-darwin); fi
    bins=()
    for t in "${targets[@]}"; do
        cargo build --release -p "$NAME" --target "$t"
        bins+=("target/$t/release/$NAME")
    done
    APP="$DIST/$NAME.app"
    rm -rf "$APP"
    mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
    # 두 CPU 를 한 실행 파일로
    lipo -create "${bins[@]}" -output "$APP/Contents/MacOS/$NAME"
    # 아이콘은 앱이 코드로 그린다 (icon.rs)
    icons=$(mktemp -d)
    "${bins[0]}" icon "$icons" >/dev/null
    cp "$icons/$NAME.icns" "$APP/Contents/Resources/$NAME.icns"
    rm -rf "$icons"
    cat >"$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundleIdentifier</key><string>io.github.chcbaram.$NAME</string>
  <key>CFBundleExecutable</key><string>$NAME</string>
  <key>CFBundleIconFile</key><string>$NAME.icns</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VER</string>
  <key>CFBundleVersion</key><string>$VER</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
    # 서명 없이도 Apple Silicon 에서 돌도록 임시(ad-hoc) 서명
    codesign --force --deep -s - "$APP"
    OUT="$DIST/$NAME-$VER-macos.zip"
    rm -f "$OUT"
    ditto -c -k --keepParent "$APP" "$OUT"
    ;;
windows)
    cargo build --release -p "$NAME"
    dir="$DIST/$NAME-$VER-windows-x64"
    rm -rf "$dir"
    mkdir -p "$dir"
    cp "target/release/$NAME.exe" "$dir/"
    cp README.md LICENSE "$dir/" 2>/dev/null || cp README.md "$dir/"
    OUT="$DIST/$NAME-$VER-windows-x64.zip"
    rm -f "$OUT"
    (cd "$DIST" && 7z a -tzip "$(basename "$OUT")" "$(basename "$dir")" >/dev/null)
    ;;
linux)
    cargo build --release -p "$NAME"
    dir="$DIST/$NAME-$VER-linux-x64"
    rm -rf "$dir"
    mkdir -p "$dir"
    cp "target/release/$NAME" "$dir/"
    cp README.md LICENSE "$dir/" 2>/dev/null || cp README.md "$dir/"
    OUT="$DIST/$NAME-$VER-linux-x64.tar.gz"
    tar -czf "$OUT" -C "$DIST" "$(basename "$dir")"
    ;;
*)
    echo "macos | windows | linux" >&2
    exit 2
    ;;
esac
echo "$OUT"
