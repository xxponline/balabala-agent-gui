#!/usr/bin/env bash
# 阶段 B 依赖门禁（change skeleton-registration-assembly 5.1）：
# 每个子系统的 normal 依赖边不得出现其它子系统或已退役基建 crate
# （shared-vocab / op-schema / service-config）；只允许 core / core-ui / 第三方。
set -euo pipefail
cd "$(dirname "$0")/.."

SUBSYSTEMS=(
  dialog-subsystem
  notice-subsystem
  file-subsystem
  asset-subsystem
  lua-language-subsystem
  cpp-language-subsystem
  workspace-subsystem
  agent-subsystem
  missive-subsystem
  detail-content-subsystem
  mcp-subsystem
)
INTERNAL=(
  dialog-subsystem
  notice-subsystem
  file-subsystem
  asset-subsystem
  lua-language-subsystem
  cpp-language-subsystem
  workspace-subsystem
  agent-subsystem
  missive-subsystem
  detail-content-subsystem
  mcp-subsystem
  shared-vocab
  op-schema
  service-config
)

fail=0
for crate in "${SUBSYSTEMS[@]}"; do
  tree="$(cargo tree -p "$crate" --edges normal --prefix none --locked 2>/dev/null || cargo tree -p "$crate" --edges normal --prefix none)"
  bad_found=0
  for bad in "${INTERNAL[@]}"; do
    [[ "$bad" == "$crate" ]] && continue
    if printf '%s\n' "$tree" | grep -qE "(^|[[:space:]])${bad} v"; then
      echo "✗ ${crate} 经 normal 依赖边引入 ${bad}"
      bad_found=1
      fail=1
    fi
  done
  if [[ "$bad_found" -eq 0 ]]; then
    echo "✓ ${crate}: normal 边零内部子系统 / 零旧基建 crate"
  fi
done

# T1 task 1.3：生产构建（normal 边）不点亮 core / core-ui 的 test-support。
prod_features="$(cargo tree -p balabala-agent-gui --edges normal -f "{p}|{f}" --locked 2>/dev/null || cargo tree -p balabala-agent-gui --edges normal -f "{p}|{f}")"
if printf '%s\n' "$prod_features" | grep -E "^(core|core-ui) v.*test-support|^(core|core-ui) v[^|]*\|.*test-support" >/dev/null; then
  echo "✗ 生产构建点亮了 test-support feature"
  printf '%s\n' "$prod_features" | grep -E "^(core|core-ui) v" | head -5
  fail=1
else
  echo "✓ 生产构建（normal 边）未点亮 core/core-ui test-support"
fi

if [[ "$fail" -ne 0 ]]; then
  echo "依赖门禁失败"
  exit 1
fi
echo "依赖门禁通过"
