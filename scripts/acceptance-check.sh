#!/usr/bin/env bash
# 4.6 手动验收自动体检 (introduce-view-model-layer)。
# 扫最近日志, 检查本程改动的失败面: ERROR 级 / panic / double-lease /
# window not found。用法: scripts/acceptance-check.sh [--release]
set -uo pipefail

# ProjectDirs(qualifier="com.balabala", org="", app="balabala-agent-gui")
# 在 macOS 解析为 "com.balabala.balabala-agent-gui" (org 空 → 两段拼接),
# 文件名为 `balabala-agent-gui_r<date>_<time>.log` (非 jsonl)。
DIRS=(
  "$HOME/Library/Application Support/com.balabala.balabala-agent-gui/logs"
  "${XDG_DATA_HOME:-$HOME/.local/share}/balabala-agent-gui/logs"
)
DIR=""
for d in "${DIRS[@]}"; do [[ -d "$d" ]] && DIR="$d" && break; done
if [[ -z "$DIR" ]]; then
  echo "✗ 未找到日志目录 (查过: ${DIRS[*]})"; exit 2
fi

LATEST=$(ls -t "$DIR"/*.log 2>/dev/null | head -1 || true)
if [[ -z "${LATEST:-}" ]]; then
  echo "✗ 未找到日志文件: $DIR"; exit 2
fi

echo "日志: $LATEST"
echo "行数: $(wc -l < "$LATEST" | tr -d ' ')"

fail=0
probe() {
  local label="$1" pat="$2" level="${3:-warn}"
  local n
  n=$(grep -ciE "$pat" "$LATEST" || true)
  if [[ "$n" -gt 0 ]]; then
    if [[ "$level" == "fail" ]]; then
      echo "✗ $label: $n 条"; grep -iE "$pat" "$LATEST" | tail -5 | sed 's/^/    /'; fail=1
    else
      echo "⚠ $label: $n 条 (人工确认是否既有)"; grep -iE "$pat" "$LATEST" | tail -3 | sed 's/^/    /'
    fi
  else
    echo "✓ $label: 0"
  fi
}

probe "panic / 未捕获崩溃"  '"level":"ERROR".*(panicked|unwrap|index out of)' fail
probe "double-lease"        '(double.?lease|already.*borrowed.*again)' fail
probe "window not found"    'window not found' warn
probe "ERROR 级记录"        '"level":"ERROR"' warn
probe "attach 失败"         'attach 失败' warn
probe "WARN 级记录"         '"level":"WARN"' warn

echo
if [[ "$fail" -ne 0 ]]; then echo "结论: ✗ 体检未通过"; exit 1; fi
echo "结论: ✓ 硬失败面为零 (⚠ 项请对照 Docs/acceptance-4.6.md 人工判断)"
