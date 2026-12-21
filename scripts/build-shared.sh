#!/usr/bin/env bash
# T1 reproducible shared-library build recipe（复刻 spikes/t1-dylib/build.sh）。
#
#  - RUSTFLAGS = -C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path：
#    宿主/插件链接共享 app_core / core_ui dylib，install_name 为 @rpath，且
#    不依赖 cargo 版本生成的 toolchain-relative rpath。
#  - --target <host-triple>：host build-script/proc-macro rlib 与 target 产物
#    分目录，避免同名不同 metadata rlib 冲突。
#  - 复制 libstd-*.dylib 到输出目录与 deps/（--target 下 rustc 的 sysroot
#    rpath 少一级；std 也是动态链接）。
#  - 工具链固定：scripts/toolchain.lock 断言；产物旁写 .toolchain 指纹。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

if [[ "${1:-}" == "--clean" ]]; then
  rm -rf "${CARGO_TARGET_DIR:-$ROOT/target}"
  shift
fi

# 工具链 pin 断言（与 build.rs 同口径；这里先跑一遍，确保脚本产物与宿主同批）。
actual_rustc="$("${RUSTC:-rustc}" --version)"
actual_cargo="$("${CARGO:-cargo}" --version)"
want_rustc="$(grep -E '^rustc ' scripts/toolchain.lock | head -1 | sed 's/[[:space:]]*$//')"
want_cargo="$(grep -E '^cargo ' scripts/toolchain.lock | head -1 | sed 's/[[:space:]]*$//')"
if [[ "$actual_rustc" != "$want_rustc"* || "$actual_cargo" != "$want_cargo"* ]]; then
  echo "toolchain mismatch: pin=[$want_rustc / $want_cargo] actual=[$actual_rustc / $actual_cargo]" >&2
  echo "请使用 pinned 工具链，或按 Docs/t1-dylib-rollout.md 升级流程改 pin 后整批重建。" >&2
  exit 1
fi
FINGERPRINT="$actual_rustc | $actual_cargo"

TARGET="${BALABALA_TARGET:-$("${RUSTC:-rustc}" -vV | awk '/^host:/{print $2}')}"
export RUSTFLAGS="${BALABALA_RUSTFLAGS:--C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path}"
echo "[build-shared] target=$TARGET RUSTFLAGS=$RUSTFLAGS"
cargo build --workspace --target "$TARGET" --locked

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
OUT="$TARGET_DIR/$TARGET/debug"
SYSROOT_LIB="$("${RUSTC:-rustc}" --print target-libdir --target "$TARGET")"
SHARED_LIBS=(libapp_core.dylib libcore_ui.dylib)
PLUGIN_LIBS=()
while IFS=' ' read -r domain lib symbol; do
  [[ -z "$domain" || "$domain" == \#* ]] && continue
  PLUGIN_LIBS+=("$lib")
done < scripts/plugins.list

mkdir -p "$OUT/deps"
cp "$SYSROOT_LIB"/libstd-*.dylib "$OUT/"
cp "$SYSROOT_LIB"/libstd-*.dylib "$OUT/deps/"

missing=()
for lib in "${SHARED_LIBS[@]}" "${PLUGIN_LIBS[@]}"; do
  if [[ ! -f "$OUT/$lib" ]]; then
    missing+=("$OUT/$lib")
  fi
done
if [[ ${#missing[@]} -gt 0 ]]; then
  echo "build-shared missing required artifacts:" >&2
  printf '  %s\n' "${missing[@]}" >&2
  exit 1
fi

# 工具链指纹：全局文件 + 每个构建产物侧车（加载器/打包脚本逐个校验）。
printf '%s\n' "$FINGERPRINT" > "$OUT/.toolchain"
for lib in "${SHARED_LIBS[@]}" "${PLUGIN_LIBS[@]}"; do
  cp "$OUT/$lib" "$OUT/deps/$lib"
  printf '%s\n' "$FINGERPRINT" > "$OUT/$lib.toolchain"
done
if [[ -f "$OUT/balabala-agent-gui" ]]; then
  printf '%s\n' "$FINGERPRINT" > "$OUT/balabala-agent-gui.toolchain"
fi

echo "[build-shared] ok:"
ls -lh "$OUT"/balabala-agent-gui "$OUT"/libapp_core.dylib "$OUT"/libcore_ui.dylib "$OUT"/libstd-*.dylib
echo "[build-shared] plugins: ${PLUGIN_LIBS[*]}"
echo "[build-shared] toolchain fingerprint:"
printf '%s\n' "$FINGERPRINT" | sed 's/^/  /'
