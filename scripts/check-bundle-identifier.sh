#!/usr/bin/env bash
# 打包自检 (change fix-packaged-bundle-identifier, design D3):
# .app 的 Info.plist 必须携带**非空 + 反向域名**形态的 CFBundleIdentifier。
#
# 为什么需要这道闸: cargo-bundle 0.12 对主 target 的 identifier 兜底是空串
# (settings.rs:560), 缺 [package.metadata.bundle] 配置时**静默**产出
# CFBundleIdentifier = "" —— 空 identifier 会让打包形态的原生弹框
# (+[NSOpenPanel openPanel] → NULL → objc2 none_fail) 主线程 panic 即崩,
# 且 release 无控制台, 用户看到的只是"应用无声消失"。
#
# 用法: scripts/check-bundle-identifier.sh [<app> ...]
#   缺省检查两处打包产物:
#     target/release/bundle/osx/*.app
#     target/release/bundle/dmg/*.app
# 退出码: 0 = 全部合格; 1 = 有不合格产物 (打印 offending value); 2 = 用法/环境错
set -uo pipefail

REVERSE_DNS='^[A-Za-z0-9][A-Za-z0-9-]*(\.[A-Za-z0-9][A-Za-z0-9-]*)+$'

# 单个 .app 判决: 键缺失 / 空串 / 非反向域名 一律失败并打印 offending value。
check_one() {
  local app="$1"
  local plist="$app/Contents/Info.plist"
  if [[ ! -f "$plist" ]]; then
    echo "✗ $app: 找不到 Contents/Info.plist"
    return 1
  fi
  local raw
  if ! raw=$(plutil -extract CFBundleIdentifier raw "$plist" 2>/dev/null); then
    echo "✗ $app: CFBundleIdentifier 键缺失 (offending value = <absent>)"
    return 1
  fi
  if [[ -z "${raw//[[:space:]]/}" ]]; then
    echo "✗ $app: CFBundleIdentifier 为空 (offending value = \"\")"
    return 1
  fi
  if [[ ! "$raw" =~ $REVERSE_DNS ]]; then
    echo "✗ $app: CFBundleIdentifier 非反向域名 (offending value = \"$raw\")"
    return 1
  fi
  echo "✓ $app: CFBundleIdentifier = $raw"
  return 0
}

# 无参 = 查两处缺省产物 (存在哪个查哪个; 一个都没有 = 环境错)。
if [[ $# -eq 0 ]]; then
  shopt -s nullglob
  apps=(target/release/bundle/osx/*.app target/release/bundle/dmg/*.app)
  shopt -u nullglob
  if [[ ${#apps[@]} -eq 0 ]]; then
    echo "✗ 未找到打包产物 (先跑 scripts/package.sh 或 cargo bundle -r)"
    exit 2
  fi
else
  apps=("$@")
fi

fail=0
for app in "${apps[@]}"; do
  check_one "$app" || fail=1
done

if [[ $fail -ne 0 ]]; then
  echo "结论: ✗ bundle identifier 自检未通过"
  exit 1
fi
echo "结论: ✓ bundle identifier 自检通过 (${#apps[@]} 个产物)"
