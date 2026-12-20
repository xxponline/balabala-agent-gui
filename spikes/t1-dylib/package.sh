#!/usr/bin/env bash
# S7: assemble a minimal macOS .app bundle with dylibs in Contents/Frameworks,
# fix rpath, ad-hoc codesign, launch and verify plugin registration.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"
TARGET="${PROBE_TARGET:-$(rustc -vV | awk '/^host:/{print $2}')}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
OUT="$TARGET_DIR/$TARGET/debug"
if [[ ! -x "$OUT/probe-host" || ! -f "$OUT/libprobe_plugin.dylib" ]]; then
  "$ROOT/build.sh"
fi

APP="$ROOT/bundle/ProbeHost.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Frameworks"

cp "$OUT/probe-host" "$APP/Contents/MacOS/probe-host"
cp "$OUT"/libprobe_core.dylib "$OUT"/libprobe_core_ui.dylib "$OUT"/libprobe_plugin.dylib "$APP/Contents/Frameworks/"
cp "$OUT"/libstd-*.dylib "$APP/Contents/Frameworks/"

cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>ProbeHost</string>
  <key>CFBundleDisplayName</key><string>ProbeHost</string>
  <key>CFBundleIdentifier</key><string>com.balabala.probe-host</string>
  <key>CFBundleVersion</key><string>0.1.0</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleExecutable</key><string>probe-host</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# The executable lives in Contents/MacOS, dylibs in Contents/Frameworks.
# `-C rpath` gave @rpath install names, but not every dylib got @loader_path
# (libprobe_core only got the broken toolchain-relative rpath because it only
# depends on libstd). Install an explicit @loader_path rpath on every dylib
# and @executable_path/../Frameworks on the exe, then sign.
if ! otool -l "$APP/Contents/MacOS/probe-host" | grep -q "path @executable_path/../Frameworks"; then
  install_name_tool -add_rpath "@executable_path/../Frameworks" "$APP/Contents/MacOS/probe-host"
fi
for f in "$APP/Contents/Frameworks"/*.dylib; do
  if ! otool -l "$f" | grep -q "path @loader_path/ "; then
    install_name_tool -add_rpath "@loader_path/" "$f"
  fi
done

echo "=== rpaths/install names after install_name_tool ==="
for f in "$APP/Contents/MacOS/probe-host" "$APP/Contents/Frameworks"/*.dylib; do
  echo "-- $(basename "$f")"
  otool -l "$f" | grep -A2 LC_RPATH | grep "path " || true
  otool -L "$f" | head -4 | tail -3 || true
done

echo "=== codesign (ad-hoc) ==="
for f in "$APP/Contents/Frameworks"/*.dylib; do
  codesign --force --sign - --timestamp=none "$f"
done
codesign --force --sign - --timestamp=none "$APP/Contents/MacOS/probe-host"
codesign --force --sign - --timestamp=none "$APP"
echo "codesign verify:"
codesign --verify --verbose=2 "$APP/Contents/MacOS/probe-host"
for f in "$APP/Contents/Frameworks"/*.dylib; do
  codesign --verify --verbose=1 "$f"
done

echo "=== run bundled app (no PROBE_PLUGIN_PATH; resolved via Contents/Frameworks) ==="
unset PROBE_PLUGIN_PATH || true
"$APP/Contents/MacOS/probe-host" run | tee "$ROOT/bundle/bundle-run-evidence.txt"

echo "=== bundle real window (optional extra) ==="
export PROBE_UI_REPORT="$ROOT/bundle/bundle-ui-report.txt"
rm -f "$PROBE_UI_REPORT"
"$APP/Contents/MacOS/probe-host" ui || true
cat "$PROBE_UI_REPORT" 2>/dev/null || true

echo "=== bundle ok: $APP ==="
