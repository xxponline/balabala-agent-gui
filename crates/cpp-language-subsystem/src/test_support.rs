//! design D12: 假 clangd 桩 — 脚本化子进程，无头测试用。
//!
//! 行为（对齐真 clangd 的最小面，配合 D2 翻转后的 didOpen 生命周期）：
//! - `initialize`(id0) → 固定应答；
//! - `textDocument/didOpen` → **推送该文件的诊断**（"stub diagnostic"，
//!   ERROR 级）——桩只对打开的文件推诊断，与真 clangd 同语义；
//! - `textDocument/didClose` → **推空诊断列表**（真 clangd 关闭时清
//!   客户端显示的行为）——用于验证壳侧"忽略空推送、诊断不丢"规则；
//! - `workspace/symbol` → 固定命中 `stub_connect`（line4/col9 0-based
//!   → 1-based 5/10）；query 含 `die` → 立即退出（EOF → Failed 测试缝）。
//!
//! 分帧读写为 POSIX `sh`（`dd bs=1 count=N` 精确取帧体）—— spawn 类
//! 测试 `#[cfg(unix)]`；解析/配置类测试跨平台（不 spawn）。

use std::path::{Path, PathBuf};

/// 在 `dir` 写入可执行桩 `clangd`（unix 补执行位），返回**目录**
/// （配置 ask / PATH 测试缝都以目录为入参）。
#[cfg(any(test, feature = "test-support"))]
pub fn write_stub_clangd(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).expect("mkdir stub dir");
    let bin = dir.join("clangd");
    std::fs::write(&bin, SCRIPT).expect("write stub clangd");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))
            .expect("chmod stub clangd");
    }
    dir.to_path_buf()
}

#[cfg(any(test, feature = "test-support"))]
const SCRIPT: &str = r#"#!/bin/sh
# fake clangd (cpp-language-subsystem design D12 / D2 翻转后生命周期)
uri="file:///stub"
len=""
while IFS= read -r line; do
  line=$(printf '%s' "$line" | tr -d '\r')
  case "$line" in
    Content-Length:*)
      len=$(printf '%s' "${line#Content-Length:}" | tr -d ' ')
      ;;
    "")
      [ -n "$len" ] || continue
      body=$(dd bs=1 count="$len" 2>/dev/null)
      len=""
      case "$body" in
        *'"method":"initialize"'*)
          id=$(printf '%s' "$body" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
          u=$(printf '%s' "$body" | sed -n 's/.*"uri":"\([^"]*\)".*/\1/p')
          [ -n "$u" ] && uri="$u"
          resp='{"jsonrpc":"2.0","id":'"$id"',"result":{"capabilities":{}}}'
          printf 'Content-Length: %d\r\n\r\n%s' "${#resp}" "$resp"
          ;;
        *textDocument/didOpen*)
          # 真 clangd 语义: 只对打开的文件推诊断 (首次推送 = 构建完成信号)
          uri=$(printf '%s' "$body" | sed -n 's/.*"uri":"\([^"]*\)".*/\1/p')
          resp='{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"'"$uri"'","diagnostics":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":5}},"severity":1,"message":"stub diagnostic"}]}}'
          printf 'Content-Length: %d\r\n\r\n%s' "${#resp}" "$resp"
          ;;
        *textDocument/didClose*)
          # 真 clangd 语义: 关闭时推空列表清客户端显示 — 壳侧须忽略空推送
          # (诊断保留, design D2 option B)。
          uri=$(printf '%s' "$body" | sed -n 's/.*"uri":"\([^"]*\)".*/\1/p')
          resp='{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"'"$uri"'","diagnostics":[]}}'
          printf 'Content-Length: %d\r\n\r\n%s' "${#resp}" "$resp"
          ;;
        *workspace/symbol*)
          id=$(printf '%s' "$body" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
          q=$(printf '%s' "$body" | sed -n 's/.*"query":"\([^"]*\)".*/\1/p')
          case "$q" in
            *die*) exit 0 ;;
          esac
          resp='{"jsonrpc":"2.0","id":'"$id"',"result":[{"name":"stub_connect","kind":12,"location":{"uri":"'"$uri"'/stub.cpp","range":{"start":{"line":4,"character":9},"end":{"line":4,"character":17}}}}]}'
          printf 'Content-Length: %d\r\n\r\n%s' "${#resp}" "$resp"
          ;;
      esac
      ;;
  esac
done
"#;
