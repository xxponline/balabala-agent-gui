# Tasks

## 1. 骨架与依赖确认

- [x] 1.1 建 `crates/cpp-language-service`（workspace 成员 + 根 Cargo.toml 路径依赖），确认 LSP 分帧无需新依赖（`Content-Length` ~50 行 BufReader；`lsp-types` 若用只在 backend.rs 私有出现，design D3/D9）—— 验证：`cargo build` 过，`cargo tree -p cpp-language-service` 无计划外新 crate
- [x] 1.2 `types.rs` 后端中立类型：`SymbolHit`/`CppDiagnostic`/`IndexStatus`（含 clangd 解析来源字段 + 提示，design D5）—— 验证：单元测试构造/序列化

## 2. LSP 客户端 + 进程监督 (design D3/D4)

- [x] 2.1 `backend.rs`：私有 `Backend` trait + `resolve_clangd()`（配置目录 → PATH → Err；`clangd`/`clangd.exe` 双拼写）—— 验证：单元测试 配置命中/回落 PATH/全落空 三路（PATH 路用临时目录桩可执行文件）
- [x] 2.2 客户端线程：spawn、initialize 握手、请求队列（pending map + corr 配对）、push 累积、EOF → Failed、代际丢弃陈旧应答 —— 验证：以脚本桩假 clangd（回握手+回固定应答）做无头测试
- [x] 2.3 `workspace/symbol` 请求 → `Vec<SymbolHit>` 映射 + `publishDiagnostics` 累积 → 快照 —— 验证：桩进程测试命中与诊断字段完整

## 3. 总线服务面 (design D7)

- [x] 3.1 `contract.rs`：`CppContract` + 两 ask（`set_roots`/`search`）+ `set_clangd_path` ask + 两 tell + `OpResult`/`SearchHits{query 回显}`/`IndexSnapshot` —— 验证：`openspec validate` 语义对照（reply 配对、query 回显）
- [x] 3.2 `CppIndexService` impl Service + factory：实例态 `Arc<RwLock>`、代际、`handle()` 分派、watch 握手、phase 翻转必推 + ≥1s 节流 —— 验证：instance_tests（对齐 lua `instance_tests.rs` 形态）：注入→搜索→快照→清空
- [x] 3.3 配置 ask：校验 → `service_config::save`（`.balabala.clangd.json`）→ 回执；拒绝不落盘；损坏文件回落默认 —— 验证：测试断言 拒绝零写入 + 接受单点写入 + 坏文件默认值

## 4. GUI 接线 (lua 模板)

- [x] 4.1 `service_layer.rs`：`cpp_id` + `cpp_view`/`cpp_hits` 镜像 + pending 台账 + `cpp_watch_sent` 握手 + `CtrlOp` 扩展 —— 验证：service_layer 测试（镜像落点、陈旧回执不覆盖、失败 notice 点名）
- [x] 4.2 `cpp-index` debug 视图（住 crate，`LuaHost` 窄缝同款）+ `register_builtin()` 工厂 —— 验证：`lua_index_tests` 同构集成测试（装配链开签→注入→状态/命中/诊断渲染）

## 5. 配置面板 (design D6/D8，依赖 change `service-config`)

- [x] 5.1 clangd 配置面板实体（住 crate）：目录输入 + rfd 浏览 + 解析状态行（Configured/PATH 回落提示/未找到）+ 提交发 `set_clangd_path` —— 验证：view 测试渲染行 + 提交发出的 ask 载荷
- [x] 5.2 注册进 `service-config` 面板注册表（装配期）→ View > Settings… 可开 —— 验证：装配测试断言注册 + 菜单测试开签

## 6. 验证

- [x] 6.1 全量 `cargo test` + `openspec validate cpp-language-service --strict` —— 验证：全绿
- [x] 6.2 真机冒烟（有 clangd 的机器）：注入真实 C++ 目录 → 符号搜索命中 → 诊断出现 → 配置目录改路径生效/回落提示可见；无 clangd 机器走失败路径 —— 验证：手测记录（含 PATH 解析，git.exe 前例坑）
  - **手测记录（2026-11-27，macOS + Apple clangd 21.0.0 `/usr/bin/clangd`，
    跑法 `cargo test -p cpp-language-service real_clangd_smoke -- --ignored`）**：
    - 注入真实 C++ fixture → 握手 Idle 24ms → `workspace/symbol` 命中
      `smoke_add @ smoke.cpp:1:5`（真符号/位置/分类）
    - 诊断到达：`error smoke.cpp:2 Use of undeclared identifier
      'undefined_identifier_xyz'`（didOpen → 真 publishDiagnostics）
    - `set_clangd_path(/usr/bin)` → roots 活跃立即重启 → `source=Configured`
    - 陈旧配置（/nonexistent）→ PATH 回落 + hint `configured path
      /nonexistent/llvm-dir missed, fell back to PATH`（回落不静默）
    - 空 PATH（`path_override` 测试缝，等价无 clangd 机器）→ 注入失败
      `clangd not found: ...` + `phase=Failed` + `source=NotFound`
    - PATH 解析走进程环境真值（git.exe PATH 前例的等价覆盖）
    - **过程发现（已闭环）**：背景索引是 CDB 广播驱动、诊断只随 didOpen
      推送（根因记录见 design Open Questions）→ 按 D2 翻转
      （didOpen → 首推门 → didClose，option B）后冒烟转绿

## Workflow follow-up

- 依赖 change `service-config` 先落地（注册表/Settings 入口/文件帮助）
- 归档：`openspec archive cpp-language-service`
