#!/usr/bin/env bash
# T1 macOS bundle 打包/签名（复刻 spikes/t1-dylib/package.sh）。
#   Contents/MacOS/<host>
#   Contents/Frameworks/{libapp_core.dylib, libcore_ui.dylib, 各插件 cdylib,
#                         libstd-*.dylib, .toolchain, *.toolchain 侧车}
# 缺任一必需工件 / 工具链指纹不符 → 显式点名失败，且不产出 .app。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
TARGET="${BALABALA_TARGET:-$("${RUSTC:-rustc}" -vV | awk '/^host:/{print $2}')}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
OUT="$TARGET_DIR/$TARGET/debug"
APP="${BALABALA_BUNDLE_DIR:-$ROOT/dist/BalabalaAgentGui.app}"
HOST_BIN="balabala-agent-gui"
SHARED_LIBS=(libapp_core.dylib libcore_ui.dylib)
PLUGIN_LIBS=()
while IFS=' ' read -r domain lib symbol; do
  [[ -z "$domain" || "$domain" == \#* ]] && continue
  PLUGIN_LIBS+=("$lib")
done < scripts/plugins.list

fingerprint="$("$ROOT/scripts/toolchain-fingerprint.sh")"
# 必需工件集合：宿主 + 共享 dylib + 各插件 + libstd
missing=()
[[ -f "$OUT/$HOST_BIN" ]] || missing+=("$OUT/$HOST_BIN")
for lib in "${SHARED_LIBS[@]}" "${PLUGIN_LIBS[@]}"; do
  [[ -f "$OUT/$lib" ]] || missing+=("$OUT/$lib")
done
std_libs=("$OUT"/libstd-*.dylib)
if [[ ! -e "${std_libs[0]}" ]]; then
  missing+=("$OUT/libstd-*.dylib")
fi
if [[ ${#missing[@]} -gt 0 ]]; then
  echo "package-shared: 缺少必需工件，拒绝打包：" >&2
  printf '  %s\n' "${missing[@]}" >&2
  exit 1
fi

# 工具链指纹校验：目录总指纹 + 每个工件侧车；不一致点名拒绝（混用产物）。
if [[ ! -f "$OUT/.toolchain" ]]; then
  echo "package-shared: 缺少工具链指纹文件 $OUT/.toolchain" >&2
  exit 1
fi
if [[ "$(cat "$OUT/.toolchain")" != "$fingerprint" ]]; then
  echo "package-shared: 工具链指纹不匹配（产物目录 vs 当前工具链）" >&2
  echo "  当前: $fingerprint" >&2
  echo "  产物: $(cat "$OUT/.toolchain")" >&2
  exit 1
fi
for f in "$HOST_BIN" "${SHARED_LIBS[@]}" "${PLUGIN_LIBS[@]}"; do
  sidecar="$OUT/$f.toolchain"
  if [[ ! -f "$sidecar" ]]; then
    echo "package-shared: 缺少工件工具链侧车 $sidecar（混用/旧产物拒绝打包）" >&2
    exit 1
  fi
  if [[ "$(cat "$sidecar")" != "$fingerprint" ]]; then
    echo "package-shared: 工件工具链指纹不匹配: $f" >&2
    echo "  当前: $fingerprint" >&2
    echo "  产物: $(cat "$sidecar")" >&2
    exit 1
  fi
done

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Frameworks"

cp "$OUT/$HOST_BIN" "$APP/Contents/MacOS/$HOST_BIN"
for lib in "${SHARED_LIBS[@]}" "${PLUGIN_LIBS[@]}"; do
  cp "$OUT/$lib" "$APP/Contents/Frameworks/$lib"
done
cp "$OUT"/libstd-*.dylib "$APP/Contents/Frameworks/"
mkdir -p "$APP/Contents/Resources/toolchain"
cp "$OUT/.toolchain" "$APP/Contents/Resources/toolchain/.toolchain"
cp "$OUT/$HOST_BIN.toolchain" "$APP/Contents/Resources/toolchain/$HOST_BIN.toolchain"
for lib in "${SHARED_LIBS[@]}" "${PLUGIN_LIBS[@]}"; do
  cp "$OUT/$lib.toolchain" "$APP/Contents/Resources/toolchain/$lib.toolchain"
done

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>BalabalaAgentGui</string>
  <key>CFBundleDisplayName</key><string>Balabala Agent GUI</string>
  <key>CFBundleIdentifier</key><string>com.balabala.balabala-agent-gui</string>
  <key>CFBundleVersion</key><string>0.1.0</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleExecutable</key><string>$HOST_BIN</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>BalabalaToolchainFingerprint</key><string>$(printf '%s' "$fingerprint" | tr '\n' ';')</string>
</dict>
</plist>
PLIST

# 宿主在 Contents/MacOS：显式 @executable_path/../Frameworks；
# 每个 Frameworks dylib 显式 @loader_path/（幂等检查后补）。
# 同时清掉 cargo `-C rpath` 生成的 toolchain 相对 rpath（否则 libstd 会
# 优先解析到 ~/.rustup 的 sysroot 而不是 bundle 的 Frameworks）。
sanitize_rpaths() {
  local file="$1"
  shift
  local keep=("$@")
  local rp
  while IFS= read -r rp; do
    [[ -z "$rp" ]] && continue
    local allowed=0
    for k in "${keep[@]}"; do
      [[ "$rp" == "$k" ]] && allowed=1
    done
    if [[ "$allowed" -eq 0 ]]; then
      install_name_tool -delete_rpath "$rp" "$file" 2>/dev/null || true
    fi
  done < <(otool -l "$file" | awk '/LC_RPATH/{f=1} f && /path /{print $2; f=0}')
}
sanitize_rpaths "$APP/Contents/MacOS/$HOST_BIN" "@loader_path" "@loader_path/" "@executable_path/../Frameworks"
if ! otool -l "$APP/Contents/MacOS/$HOST_BIN" | grep -E "path @executable_path/../Frameworks" >/dev/null; then
  install_name_tool -add_rpath "@executable_path/../Frameworks" "$APP/Contents/MacOS/$HOST_BIN"
fi
for f in "$APP/Contents/Frameworks"/*.dylib; do
  sanitize_rpaths "$f" "@loader_path" "@loader_path/"
  if ! otool -l "$f" | grep -E "path @loader_path" >/dev/null; then
    install_name_tool -add_rpath "@loader_path/" "$f"
  fi
done

# ad-hoc codesign：先签所有 Framework dylib，再签宿主，再签 .app。
for f in "$APP/Contents/Frameworks"/*.dylib; do
  codesign --force --sign - --timestamp=none "$f" >/dev/null
done
codesign --force --sign - --timestamp=none "$APP/Contents/MacOS/$HOST_BIN" >/dev/null
codesign --force --sign - --timestamp=none "$APP" >/dev/null

codesign --verify --verbose=2 "$APP/Contents/MacOS/$HOST_BIN" >/dev/null 2>&1
for f in "$APP/Contents/Frameworks"/*.dylib; do
  codesign --verify --verbose=1 "$f" >/dev/null 2>&1
done
codesign --verify --verbose=2 "$APP" >/dev/null 2>&1

echo "BUNDLE_OK $APP"
echo "  host: $APP/Contents/MacOS/$HOST_BIN"
echo "  shared: ${SHARED_LIBS[*]}"
echo "  plugins: ${PLUGIN_LIBS[*]}"
echo "  std: $(basename "${std_libs[0]}")"
