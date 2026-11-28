# Tasks

## 1. crate：契约 + 实例态服务核心（与单例并存）

- [x] 1.1 `crates/lua-language-service` 增加 `service-core` 依赖并新增
      `contract.rs`（`KIND_LUA_SET_ROOTS`/`KIND_LUA_SEARCH`/
      `KIND_LUA_WATCH`/`KIND_LUA_INDEX_CHANGED`、`SetRootsReq`/
      `SearchReq`/`SearchHits`/`WatchReq`/`IndexChanged`/`IndexSnapshot`、
      `LuaContract` marker）——验证：`cargo build -p lua-language-service`
      通过，`cargo test -p lua-language-service` 既有测试全绿。
- [x] 1.2 抽共享核心：`ServiceState`/worker/代际 abort/分批喂文件/诊断
      sweep 参数化为以 `Arc<RwLock<ServiceState>>` 为入参（单例与实例
      两面共用一份逻辑），单例改持同一 `Arc`，自由函数签名不变——验证：
      既有 `service_tests` 全部通过（行为零变化）。
- [x] 1.3 `impl Service for LuaIndexService`：`start()` 不起线程；
      `handle()` 四分支（`set_roots` 惰性 spawn worker + 立即 ack、
      `search` 读锁同步答并回显 query、`watch` 记 watcher、未知 kind
      落死信），实例 drop 即 worker 退线程——验证：`cargo build -p
      lua-language-service` 通过。
- [x] 1.4 crate 内 testkit（仿 service-core 的 `TestMessaging` 构造
      `ServiceCtx`）+ 实例态测试：ack 回执、空 workspace 搜索为空、
      全量替换、惰性 worker（`start()` 后无线程、首注入才起）、代际
      中止——验证：`cargo test -p lua-language-service` 通过且新测试
      不使用 `TEST_LOCK`（可与旧测试并行）。
- [x] 1.5 推送语义：worker 在状态写点执行"phase 翻转必推、进度距上次
      推送 ≥1s 才推"的节流判断（上次推送时间作可注入字段），经
      `messaging.tell` 直推 watcher，`IndexSnapshot` 携带 status +
      diagnostics——验证：测试断言 InProgress 快速到达、Idle 封含全量
      诊断、未过期进度不推/过期必推、无 watcher 时零推送。

## 2. `service_layer` 接线

- [x] 2.1 `bootstrap`：`register_contract("lua", LuaContract)` +
      `register_internal("lua", …)` + `load` + `subscribe_state` +
      状态补发元组加 `("lua", …)` 一项（不加 cfg 门控）——验证：
      `service_layer` 测试断言 `lua` 实例入表且状态翻转送达 GUI
      （仿 `asset_service_loads_and_reports_state`）。
- [x] 2.2 `pump()` watch 握手：见 `lua` 实例 `Available` 事件补发
      `KIND_LUA_WATCH`（`lua_watch_sent` 一次性守卫，进补发时序同款
      分支）——验证：测试断言 loading 期不发、Available 后握手恰好一次。
- [x] 2.3 `pump()` 消费与镜像：`INDEX_CHANGED` 落 `lua_view` 镜像；
      `SEARCH_REPLY` 按 query 比对落 `lua_hits`（陈旧回执丢弃）；
      `OP_REPLY` 经 `pending_ops` 配对（失败进 notice）；search 的
      route error 配对 `pending_search` 后**静默移除**——验证：测试
      断言注入 ask 后镜像 InProgress→Idle+诊断、陈旧回执不覆盖、
      search 失败零 notice。
- [x] 2.4 `submit_lua_set_roots` / `submit_lua_search`（`Route::Service
      ("lua")`、`listener.submit` 默认超时、`pending_search` 台账新
      submit 覆盖清理旧 corr）——验证：测试断言注入失败产生点名
      notice、成功路径 ack 配对无噪音。

## 3. `LuaHost` 窄缝 + view 切换

- [x] 3.1 crate 内 `pub trait LuaHost`（`snapshot`/`hits`/`search`/
      `set_roots`，返回类型全部用契约类型）+ `LuaIndexView` 注入
      `Arc<dyn LuaHost>`：render 改读 host 镜像，inject/browse/搜索
      改走 host，1s tick 保留——验证：`view_tests` 改注入 fake host
      （内存镜像 + 记录 submit），全部渲染/交互语义（含 browse 取消、
      空输入清空、行文截断）在 `cargo test -p lua-language-service`
      下通过。
- [x] 3.2 binary 侧 `AppLuaHost`（`src/shell`，持 `WeakEntity<
      TerminalApp>`）实现 `LuaHost`：读 `service_layer.lua_view`/
      `lua_hits` 镜像、转 `submit_lua_*`——验证：`cargo build` 通过。
- [x] 3.3 `src/debug/mod.rs` 工厂接线（`cx.weak_entity()` →
      `AppLuaHost` → view，仍为一行注册）——验证：`cargo build` 通过，
      debug 节开签渲染不 panic（现有 debug 节测试通过）。

## 4. 旧面终删 + 集成回归

- [x] 4.1 删除自由函数、`OnceLock` 单例、`TEST_LOCK` 与旧
      `service_tests` 中依赖它们的用例，crate 公开面只剩契约与类型
      （spec: reachable only through the bus / no direct-call surface）
      ——验证：`cargo build --workspace` 与
      `cargo test -p lua-language-service` 全绿。
- [x] 4.2 `src/debug/lua_index_tests.rs` 改走 `service_layer`
      （注入 = `submit_lua_set_roots`，等待 = 泵循环直到镜像 Idle，
      搜索 = submit + 回执镜像）——验证：`cargo test` 该文件通过且
      无 `TEST_LOCK` 串行依赖（可与其它测试并行）。
- [x] 4.3 GUI 集成回归（仿 `asset_overview_tests` 形态）：注入 →
      notice/镜像、loading 期注入 → 点名失败 notice、搜索失败 →
      空列表零 notice、`debug-console` 四条 lua-index 需求的场景逐条
      有对应断言——验证：`cargo test`（workspace）全绿。
- [x] 4.4 `openspec validate lua-language-service-bus --strict` 通过，
      且 `openspec show lua-language-service --type spec` 确认五条既有
      需求原文未被改动——验证：命令输出无错误/
      无长度告警。

## Workflow follow-up

- 归档 change（`openspec archive`），确认主 spec 合入四条 ADDED
  需求且既有五条保持原文。
