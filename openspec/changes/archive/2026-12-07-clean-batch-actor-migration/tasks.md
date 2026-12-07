# Tasks

## 1. config 死账本退役（D7，独立清场）

- [x] 1.1 删除 `ConfigVM`（vml/domains/config.rs）、`ServiceLayer::submit_config`、`InboundBatch.config` 桶与 drain 归组臂、相关测试；vml 再导出面同步清理。验证：`grep -rn "pending_config\|submit_config\|ConfigVM" src/ crates/` 生产零残留；`cargo test --workspace` 绿。

## 2. missive 整对迁移（D5/D6/D11，纯模板）

- [x] 2.1 目录重组：missive-service 拆 `service/`（mod.rs + ops + store 保持）、`vm/`（MissiveVM 自 vml 搬回）、`view/`（原 panel/view），contract.rs 留根；Cargo.toml 增 kameo/arc-swap/tokio（asset 同版）；vml 退化纯再导出。验证：`cargo check -p missive-service -p view-model-layer`；依赖方向 grep（service 不认识 vm）。
- [x] 2.2 服务 actor：`MissiveServiceActor` typed 消息面（create/update/claim/complete/finalize/delete/get_state/set_workspace/watch），`StoreDone`/`WorkspaceOpened` 变 typed 回投（seq 守卫原样，corr/requester 蒸发），offload 自投回环 fail-fast 重投留痕；watch=记 PushPort；旧 Envelope handle() 退役。验证：既有不变量测试（前驱/尾节点/级联删/状态只进）直驱 actor 状态核全绿；`spawn_blocking` 回投用例。
- [x] 2.3 VM actor：三态出口 + 工作区绑定自持 50ms 自愈 + debug 台账改 ask（序号回执原样）；`attach_actor`/`actor_handle` 接线。验证：无窗驱动测试（绑定重试、debug ask 配对、wake 两道门竞态）套 asset 模板全绿。
- [x] 2.4 GUI 接线：前台 16ms wake watcher、面板读快照/走命令、`InboundBatch.missive` 臂与 `submit_missive_*` 旧入口退役。验证：`cargo run` 实拍书信链（打开工作区→绑定→创建→推送→面板刷新）日志零泵相位；`cargo test --workspace` 绿。

## 3. lua 整对迁移（D2 分块自投定型）

- [x] 3.1 目录重组：lua-language-service 拆 service/vm/view 三块，LuaVM 自 vml 搬回，contract.rs 留根，依赖与再导出同 2.1。验证：`cargo check`；依赖方向 grep。
- [x] 3.2 服务 actor + 分块自投：`SetRoots` 同步半边（gen++/清后端/即刻推）→ `spawn_blocking(create_backend)` 回投 `BackendBuilt{gen}` → 自投 `IndexChunk`（≤32 文件/handler，节流推原样）→ `DiagChunk` 逐文件代际守卫；搜索 ask 直读 actor 内后端；worker 线程/`mpsc::Job`/`RwLock`/毒锁恢复全删。验证：五阶段纯核测试改喂 typed 消息全绿；代际中止用例（chunk 在途新注入，陈旧块/陈旧诊断不落地）。
- [x] 3.3 模式件专属用例：块间插队（索引进行中搜索 ask 拿到部分状态、不等整轮）；自投信箱满 fail-fast 重投留痕；节流（长索引推送 ≤1/s）。验证：新增测试全绿，门闩 actor 确定性驱动。
- [x] 3.4 VM actor + GUI 接线：LuaVM 三态出口 + watch 自持自愈 + CtrlOp 台账改 ask；前台 wake watcher、`InboundBatch.lua` 臂与 `submit_lua_*` 退役。验证：无窗测试 + `cargo run` 实拍 lua 链（注入→部分可见搜索→完成推送）零泵相位；`cargo test --workspace` 绿。

## 4. cpp 整对迁移（D3 嵌入式回执定型 + D4 读线程留任）

- [x] 4.1 目录重组：cpp-language-service 拆 service/vm/view 三块，CppVM 自 vml 搬回，contract.rs 留根，依赖与再导出同 2.1。验证：`cargo check`；依赖方向 grep。
- [x] 4.2 服务 actor + 嵌入式回执：`SearchReq{query, reply: oneshot}` handler 记 `{id→(reply,query,gen)}` 写帧即返回；读线程留任改持 PushPort+出生代际，应答/诊断/握手/EOF 投 typed 消息；`Shared` 三件套蒸发（pending/state 进 actor 字段）；解析/起进程 offload 回投 `Started{gen}`；写帧失败立即摘台账回空；EOF 摘本代回空；Drop 杀进程原样；配置落盘走 offload、唯一写者纪律不变。验证：既有 pending 配对/代际丢弃/进程监督测试改 typed 直驱全绿。
- [x] 4.3 模式件专属用例：EOF 摘台账回空（不双回执）；写帧失败立即回空；oneshot 5s 超时点名（门闩 actor 确定性命中）；读线程投递失败留痕（actor 已死）。验证：新增测试全绿。
- [x] 4.4 VM actor + GUI 接线：CppVM 三态出口 + watch 自持自愈 + CtrlOp（含 CppSetClangdPath）改 ask；前台 wake watcher、`InboundBatch.cpp` 臂与 `submit_cpp_*` 退役。验证：无窗测试 + `cargo run` 实拍 cpp 链（解析→搜索→配置改→重启进程）零泵相位；`cargo test --workspace` 绿。

## 5. 观测面与接线收口（D8）

- [x] 5.1 BusHealthVM actor 计数泛化为按域归因（四域 send_fails/ask_timeouts），脏门采样扩到三新域，debug 签第六行按域展开。验证：采样单元测试（脏门同值不 notify）+ debug 面板实拍。
- [x] 5.2 收口核验：`InboundBatch` 仅剩 sessions/solution/transport 三桶；三域旧 Envelope 入口 grep 无活残留；vml 对三域纯再导出、tokio/arc-swap 依赖不回潮。验证：grep 清单 + `cargo test --workspace` 绿。

## 6. 链路验收

- [x] 6.1 全仓回归：`cargo test --workspace` 全套件绿（对照试点 40/40 基线，新增用例计入）；`openspec validate clean-batch-actor-migration` 通过。
- [x] 6.2 三域真实链路终验：`cargo run` 各走一遍业务链（missive 创建/完成、lua 注入/搜索/诊断、cpp 解析/搜索/配置重启），日志确认服务推送→VM 快照→前台 wake 零泵相位；fail-fast 端到端（信箱满/actor 死即时失败点名进观测面）。验证：实拍日志 + 观测面计数核对。