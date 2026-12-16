#!/usr/bin/env bash
# 打包收尾入口 (change fix-packaged-bundle-identifier, design D3):
#   cargo bundle -r  →  bundle identifier 自检
# 自检不过则整个打包步骤失败, 挡住"空 identifier 静默产出"。
# 用法: scripts/package.sh            (产物: target/release/bundle/{osx,dmg}/)
set -euo pipefail
cd "$(dirname "$0")/.."

cargo bundle -r
exec scripts/check-bundle-identifier.sh
