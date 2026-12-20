#!/usr/bin/env bash
# S1-S6 verification. Run after build.sh (or invoke build.sh first).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"
TARGET="${PROBE_TARGET:-$(rustc -vV | awk '/^host:/{print $2}')}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
OUT="$TARGET_DIR/$TARGET/debug"
HOST="$OUT/probe-host"
PLUGIN="$OUT/libprobe_plugin.dylib"
CORE="$OUT/libprobe_core.dylib"
CORE_UI="$OUT/libprobe_core_ui.dylib"

if [[ ! -x "$HOST" || ! -f "$PLUGIN" ]]; then
  "$ROOT/build.sh"
fi
export RUSTFLAGS="${PROBE_RUSTFLAGS:--C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path}"
export PROBE_PLUGIN_PATH="$PLUGIN"

echo "=== S1: otool -L probe-host ==="
otool -L "$HOST"
echo "=== S1: otool -L libprobe_plugin.dylib ==="
otool -L "$PLUGIN"
echo "=== S1: dylib files in output dir ==="
ls -1 "$OUT"/*.dylib
echo "=== S1: shared core symbols (defined in dylib vs undefined in host/plugin) ==="
echo "-- defined in libprobe_core.dylib:"
nm -gU "$CORE" | grep -E "core_anchor|ONCE_COUNTER|GLOBAL_COUNTER" || true
echo "-- undefined in probe-host:"
nm -u "$HOST" | grep -E "core_anchor|probe_core" | head -5 || true
echo "-- undefined in libprobe_plugin.dylib:"
nm -u "$PLUGIN" | grep -E "core_anchor|probe_core" | head -5 || true
echo "=== S1: host/plugin are linked against the same three @rpath dylibs ==="
for f in "$HOST" "$PLUGIN"; do
  echo "-- $(basename "$f")"
  otool -L "$f" | grep -E "libprobe_core(_ui)?\.dylib|libstd-.*\.dylib" || true
done

echo "=== S2-S5: probe-host run ==="
"$HOST" run | tee "$OUT/run-evidence.txt"

echo "=== S2-S5: integration test ==="
cargo test -p probe-host --test e2e --target "$TARGET" -- --nocapture 2>&1 | tee "$OUT/e2e-test.log"

echo "=== S4: single logger / single mapping evidence (DYLD_PRINT_LIBRARIES) ==="
DYLD_PRINT_LIBRARIES=1 "$HOST" run >/dev/null 2>"$OUT/dyld-libraries.log" || true
grep -E "libprobe_core(_ui)?\.dylib|libprobe_plugin\.dylib|libstd-" "$OUT/dyld-libraries.log" | sort -u

echo "=== S6: headless gpui test ==="
cargo test -p probe-host --test gpui_headless --target "$TARGET" -- --nocapture 2>&1 | tee "$OUT/gpui-headless.log"

echo "=== S6: real window ==="
export PROBE_UI_REPORT="$OUT/ui-report.txt"
rm -f "$PROBE_UI_REPORT"
"$HOST" ui || true
if ! grep -q "^REAL_WINDOW_OK " "$PROBE_UI_REPORT" 2>/dev/null; then
  echo "real window failed; report:" >&2
  cat "$PROBE_UI_REPORT" >&2 || true
  exit 1
fi
cat "$PROBE_UI_REPORT"

echo "=== all checks passed ==="
