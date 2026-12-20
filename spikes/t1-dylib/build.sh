#!/usr/bin/env bash
# Reproducible build recipe for the T1 dylib spike.
#
# Key points:
#  - RUSTFLAGS="-C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path":
#    host/plugin link against the dylib+rlib artifacts (dylib wins), get
#    @rpath install names, and always carry @loader_path so the result is not
#    sensitive to cargo's toolchain-specific rpath generation (cargo 1.100
#    stopped emitting @loader_path next to per-unit out-dir rpaths).
#  - --target <host triple>: keeps host (build-script/proc-macro) rlibs in
#    target/debug separate from target artifacts in target/<triple>/debug,
#    avoiding mixed-format/duplicate-metadata errors in rustc.
#  - libstd-*.dylib is copied next to the outputs because rustc's -C rpath
#    sysroot relative path is off by one when --target is used (see report).
#  - Only probe-core and probe-core-ui are dylibs. Third-party crates
#    (gpui-kit/gpui/tokio/kameo/log/serde...) are statically linked into those
#    two dylibs and re-exported; host/plugin depend on them only via
#    re-exports. No vendor patching is needed.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"

if [[ "${1:-}" == "--clean" ]]; then
  rm -rf "${CARGO_TARGET_DIR:-$ROOT/target}"
  shift
fi

TARGET="${PROBE_TARGET:-$(rustc -vV | awk '/^host:/{print $2}')}"
export RUSTFLAGS="${PROBE_RUSTFLAGS:--C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path}"

echo "[build] target=$TARGET RUSTFLAGS=$RUSTFLAGS"
cargo build --workspace --target "$TARGET" --locked

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
OUT="$TARGET_DIR/$TARGET/debug"
SYSROOT_LIB="$(rustc --print target-libdir --target "$TARGET")"
mkdir -p "$OUT/deps"

# libstd dylib next to host/plugin and test binaries (all use @loader_path).
cp "$SYSROOT_LIB"/libstd-*.dylib "$OUT/"
cp "$SYSROOT_LIB"/libstd-*.dylib "$OUT/deps/"

# Convenience: test binaries live in deps/; make shared probe dylibs visible
# there too (cargo keeps the canonical copies in target/<triple>/debug).
cp "$OUT"/libprobe_core.dylib "$OUT/deps/"
cp "$OUT"/libprobe_core_ui.dylib "$OUT/deps/"

echo "[build] ok:"
ls -lh "$OUT"/probe-host "$OUT"/libprobe_*.dylib "$OUT"/libstd-*.dylib
