#!/usr/bin/env bash
# 当前工具链指纹（与 build.rs / scripts/build-shared.sh 写入的 .toolchain 同形）。
set -euo pipefail
printf '%s | %s\n' "$("${RUSTC:-rustc}" --version)" "$("${CARGO:-cargo}" --version)"
