#!/usr/bin/env bash
# 打包 + 安装到 /Applications:
#   cargo bundle -r  →  bundle identifier 自检  →  拷贝 .app 到 /Applications  →  rm -rf 构建产物
# 自检不过则不拷贝 (挡住空 identifier 的坏产物污染 /Applications)。
# 用法: scripts/install.sh
# 产物: /Applications/<name>.app  (源 target/release/bundle/ 在拷贝后被删)
set -euo pipefail
cd "$(dirname "$0")/.."

cargo bundle -r
scripts/check-bundle-identifier.sh

shopt -s nullglob
apps=(target/release/bundle/osx/*.app target/release/bundle/macos/*.app target/release/bundle/dmg/*.app)
shopt -u nullglob
if [[ ${#apps[@]} -eq 0 ]]; then
  echo "✗ 未找到打包产物 (cargo bundle -r 之后应存在 target/release/bundle/*/*.app)"
  exit 1
fi

# 优先选与 Cargo 包同名的 .app; 否则取第一个 (并提示)。
pkg="$(sed -n 's/^name = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
app=""
for a in "${apps[@]}"; do
  if [[ "$(basename "$a")" == "$pkg.app" ]]; then app="$a"; break; fi
done
if [[ -z "$app" ]]; then
  app="${apps[0]}"
  if [[ ${#apps[@]} -gt 1 ]]; then
    echo "⚠ 找到多个产物, 取第一个: $app"
  fi
fi
name="$(basename "$app")"
dest="/Applications/$name"

echo "→ 安装 $name 到 /Applications"
# 先清掉旧版本再拷贝, 避免残留文件; ditto 保留签名/扩展属性。
rm -rf "$dest"
ditto "$app" "$dest"

echo "✓ 已安装: $dest"

# 清掉构建产物, 保持 target/release 干净。
echo "→ 清理 target/release/bundle"
rm -rf target/release/bundle
