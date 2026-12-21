#!/usr/bin/env bash
# T1 S1–S8 交付验收（复刻 spikes/t1-dylib/verify.sh 并扩充插件/打包验证）：
#  - 干净重建可重复：缺产物时自动 build-shared；缺 bundle 时自动 package
#  - otool -L 断言宿主/插件均指向 @rpath 共享 dylib，无第三方独立 dylib
#  - nm 断言插件 cdylib 无折叠第三方静态副本（gpui-kit/tokio/kameo/log/serde_json）
#  - DYLD_PRINT_LIBRARIES 断言共享 dylib 各只映射一次
#  - 启动 bundle 真实窗口 smoke：断言动态插件注册 10 域 + 主窗口渲染报告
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
PLUGIN_DOMAINS=()
while IFS=' ' read -r domain lib symbol; do
  [[ -z "$domain" || "$domain" == \#* ]] && continue
  PLUGIN_LIBS+=("$lib")
  PLUGIN_DOMAINS+=("$domain")
done < scripts/plugins.list

if [[ ! -x "$OUT/$HOST_BIN" || ! -f "$OUT/libapp_core.dylib" || ! -f "$OUT/libcore_ui.dylib" ]]; then
  "$ROOT/scripts/build-shared.sh"
fi
if [[ ! -x "$APP/Contents/MacOS/$HOST_BIN" || ! -f "$APP/Contents/Frameworks/libapp_core.dylib" ]]; then
  "$ROOT/scripts/package-shared.sh"
fi

echo "=== S1: otool -L ==="
for f in "$OUT/$HOST_BIN"; do
  echo "-- $(basename "$f")"
  otool -L "$f" | sed -n '2,6p'
done
for lib in "${PLUGIN_LIBS[@]}"; do
  f="$OUT/$lib"
  echo "-- $lib"
  otool -L "$f" | sed -n '2,6p'
done

check_otool() {
  local file="$1"
  local label
  label="$(basename "$file")"
  otool -L "$file" | grep -E "@rpath/libapp_core.dylib" >/dev/null || {
    echo "verify: $label 未引用 @rpath/libapp_core.dylib" >&2; exit 1; }
  if otool -L "$file" | grep -qE "/(libgpui_kit|libtokio|libkameo|liblog|libserde|libserde_json)\\.dylib"; then
    echo "verify: $label 直接依赖了第三方独立 dylib" >&2; exit 1
  fi
  local non_system
  non_system="$(otool -L "$file" | tail -n +2 | awk '{print $1}' | grep -vE '^(/System/|/usr/lib/|@rpath/lib(app_core|core_ui|std-)|@rpath/'"$(basename "$file")"')' || true)"
  if [[ -n "$non_system" ]]; then
    echo "verify: $label 存在非共享/非系统依赖: $non_system" >&2
    exit 1
  fi
}
check_otool "$OUT/$HOST_BIN"
otool -L "$OUT/$HOST_BIN" | grep -E "@rpath/libcore_ui.dylib" >/dev/null || {
  echo "verify: host 未引用 @rpath/libcore_ui.dylib" >&2; exit 1; }
for lib in "${PLUGIN_LIBS[@]}"; do
  check_otool "$OUT/$lib"
done

echo "=== S1: 插件无折叠第三方静态副本（nm -gU 定义符号 = 0）==="
for lib in "${PLUGIN_LIBS[@]}"; do
  f="$OUT/$lib"
  count="$(nm -gU "$f" 2>/dev/null | grep -cE 'gpui_kit|tokio|kameo|_3log|serde_json' || true)"
  if [[ "$count" -ne 0 ]]; then
    echo "verify: $(basename "$f") 含 $count 个第三方定义符号（应全为 U，静态副本违规）" >&2
    nm -gU "$f" | grep -E 'gpui_kit|tokio|kameo|_3log|serde_json' | head -3 >&2
    exit 1
  fi
  echo "  ✓ $(basename "$f"): 第三方定义符号 0"
done

echo "=== S2/S4: host 非泛型锚点为 U、共享 dylib 定义 ==="
nm -u "$OUT/$HOST_BIN" | grep -E "3log.*set_logger" >/dev/null || {
  echo "verify: host 未以未定义符号引用共享 log::set_logger（疑似静态副本）" >&2; exit 1; }
nm -gU "$OUT/libapp_core.dylib" | grep -E "3log.*set_logger" >/dev/null || {
  echo "verify: libapp_core 未定义 log::set_logger" >&2; exit 1; }
echo "  ✓ host log::set_logger=U / libapp_core= T"

echo "=== S1/S4: bundle 真实窗口 smoke（动态插件）==="
report="$(mktemp -t balabala-t1-smoke-report.XXXXXX)"
dyld_log="$(mktemp -t balabala-t1-dyld.XXXXXX)"
rm -f "$report"
(
  cd "$ROOT"
  DYLD_PRINT_LIBRARIES=1 BALABALA_T1_SMOKE_REPORT="$report" \
    "$APP/Contents/MacOS/$HOST_BIN" >/dev/null 2>"$dyld_log"
) &
pid=$!
for _ in $(seq 1 240); do
  [[ -s "$report" ]] && break
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  sleep 0.25
done
if kill -0 "$pid" 2>/dev/null; then
  # 报告已写：等待 gpui quit 正常退出；超时兜底终止。
  for _ in $(seq 1 40); do
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.25
  done
  kill "$pid" 2>/dev/null || true
fi
wait "$pid" 2>/dev/null || true
if [[ ! -s "$report" ]]; then
  echo "verify: smoke 未产出报告；dyld 日志尾部：" >&2
  tail -20 "$dyld_log" >&2 || true
  exit 1
fi
echo "-- smoke report:"
cat "$report"
grep -q "^PLUGINS_REGISTERED mode=dynamic:" "$report" || {
  echo "verify: bundle 未走动态插件加载路径" >&2; exit 1; }
grep -q "count=10 " "$report" || {
  echo "verify: 动态插件注册数量不是 10" >&2; exit 1; }
for domain in "${PLUGIN_DOMAINS[@]}"; do
  grep -q "names=.*$domain" "$report" || {
    echo "verify: smoke 报告缺少插件域 $domain" >&2; exit 1; }
done
grep -q "^MAIN_WINDOW_OK " "$report" || {
  echo "verify: 主窗口渲染 smoke 未通过" >&2; exit 1; }
plugin_log_cnt="$(grep -c "plugin register ok:" "$dyld_log" || true)"
[[ "$plugin_log_cnt" -eq 10 ]] || {
  echo "verify: 插件日志经共享 core 漏斗进宿主 logger 计数=$plugin_log_cnt（期望 10）" >&2; exit 1; }
echo "  ✓ plugin logs reached host logger sink (10 records)"

echo "=== S4: DYLD_PRINT_LIBRARIES 单映射 ==="
for name in libapp_core.dylib libcore_ui.dylib libstd- "${PLUGIN_LIBS[@]}"; do
  if [[ "$name" == "libstd-" ]]; then
    cnt="$(grep -c "libstd-.*\\.dylib" "$dyld_log" || true)"
  else
    cnt="$(grep -c "$name" "$dyld_log" || true)"
  fi
  if [[ "$cnt" -lt 1 ]]; then
    echo "verify: dyld 日志未出现 $name" >&2
    tail -30 "$dyld_log" >&2 || true
    exit 1
  fi
done
# 共享 dylib 路径只允许来自 bundle 的 Frameworks（且主映射只一次；只数
# DYLD_PRINT_LIBRARIES 的 dyld 行，避免把宿主 console 日志行算进去）。
dyld_lines="$(grep "^dyld\[" "$dyld_log" || true)"
for name in libapp_core.dylib libcore_ui.dylib; do
  cnt="$(printf '%s\n' "$dyld_lines" | grep -c "/Contents/Frameworks/$name" || true)"
  [[ "$cnt" -eq 1 ]] || {
    echo "verify: $name 在 bundle 中应只映射一次，实际 $cnt 次" >&2
    printf '%s\n' "$dyld_lines" | grep "$name" >&2 || true
    exit 1; }
done
std_cnt="$(printf '%s\n' "$dyld_lines" | grep -c "/Contents/Frameworks/libstd-.*\.dylib" || true)"
[[ "$std_cnt" -eq 1 ]] || {
  echo "verify: libstd 应从 bundle Frameworks 加载一次，实际 $std_cnt 次" >&2
  printf '%s\n' "$dyld_lines" | grep "libstd-" >&2 || true
  exit 1; }
for lib in "${PLUGIN_LIBS[@]}"; do
  cnt="$(printf '%s\n' "$dyld_lines" | grep -c "/Contents/Frameworks/$lib" || true)"
  [[ "$cnt" -eq 1 ]] || {
    echo "verify: 插件 $lib 在 bundle 中应只加载一次，实际 $cnt 次" >&2
    printf '%s\n' "$dyld_lines" | grep "$lib" >&2 || true
    exit 1; }
  echo "  ✓ $lib loaded from Frameworks once"
done
echo "  ✓ shared dylibs + libstd loaded from Frameworks once"

echo "=== S7: 工具链指纹 ==="
fingerprint="$("$ROOT/scripts/toolchain-fingerprint.sh")"
fp_dir="$APP/Contents/Resources/toolchain"
[[ -f "$fp_dir/.toolchain" ]] || {
  echo "verify: bundle 缺少 Contents/Resources/toolchain/.toolchain" >&2; exit 1; }
[[ "$(cat "$fp_dir/.toolchain")" == "$fingerprint" ]] || {
  echo "verify: bundle .toolchain 指纹与当前工具链不匹配" >&2; exit 1; }
for lib in "$HOST_BIN" "${SHARED_LIBS[@]}" "${PLUGIN_LIBS[@]}"; do
  [[ -f "$fp_dir/$lib.toolchain" ]] || {
    echo "verify: bundle 缺少 $lib.toolchain 侧车" >&2; exit 1; }
  [[ "$(cat "$fp_dir/$lib.toolchain")" == "$fingerprint" ]] || {
    echo "verify: bundle $lib 工具链指纹不匹配" >&2; exit 1; }
done
echo "  ✓ bundle toolchain fingerprint matches"

echo "=== all shared-dylib checks passed ==="
