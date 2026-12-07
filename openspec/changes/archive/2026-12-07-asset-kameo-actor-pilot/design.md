# Design

## Context

Asset 数据链今天是:服务(driver task)→ Router outlet → GUI Listener 排队 →
50ms 泵 `drain` → `InboundBatch.asset` 桶 → `dispatch` → `Entity<AssetVM>` 实体壳
→ `notify_panels` 广播 → `AssetOverview` 代数比对 → render(全链 5 次线程边界,
相位开销 50-100ms,函数级走线见探索记录)。本票把 asset 域整对改为 kameo actor,
其余六域仍走 Envelope/Router 通路(双机制共存是有期限过渡)。kameo 0.22.2 已在
编译面(agent-service/example-plugin/pi-shell-rs 同源)。动机与范围见 proposal.md
— Why / What Changes;行为合同见 specs 两份 delta。

## Goals / Non-Goals

**Goals:**
- Asset 域从服务推达到面板上屏的**相位开销 ≈ 0**(验收样本 = 探索期链 1)。
- 定型后续 8 域复制的模板:VM actor 三态出口(快照/命令/效果)、wake 协议、
  fail-fast 信箱、监督分工、观测口。
- 删除该域的自定义消息簿记(corr 台账、dispatch 分支、实体壳)。

**Non-Goals:**
- 不动其余六域、GUI 旧桥(除 asset 分支)、TabsVM/TabSurface/焦点对齐、
  插件装载/指纹/契约单例、`AgentTerminal` 高速信道豁免。
- 不删 Router/Instances/driver(阶段 4);不做回边事件化(TabsVM 迁移票)。
- 不迁移 viewer 签主线程读盘(已挂账 `Docs/pending-decisions.md`,独立评估)。

## Decisions

**D1 终局 = 全仓 actor(方案 A),本票 = 阶段 1/4。**
迁移表:asset(本票)→ lua/cpp → missive/config/bus_health → solution →
agent/sessions(最后,attach/焦点最脆)→ 阶段 4 删 Router 大杂烩。
替代方案 C(执行 kameo 化 + 保留 Router 传输)被否:corr/超时/死信/追踪是
通用机制,kameo + tokio + 日志面可替代;保留两套并行比迁移更贵。

**D2 线程契约 = 逻辑执行流,不写死物理线程。**
每 actor = 一条逻辑执行流(tokio task,信箱顺序处理、状态独占、无锁);物理
宿主 = 共享 runtime,阻塞活一律 `spawn_blocking`(asset 枚举已有
`offload_tests` 看守)。"每 VM/Service 独立线程"落实在逻辑轴;kameo 的 actor
即 task(kameo 0.22.2 `spawn` = 新 tokio task),CPU 隔离档(每 actor 专用
OS 线程)留待有实需再升,不进契约。

**D3 监督分工(雷①定案)。** kameo 自动重启禁用;actor 崩溃只上报
Supervisor(`service-lifecycle` 的 "Supervisor-only recovery" 原样生效),
重建只经显式 `retry()`/`enable()`。实现上 kameo 不挂任何
`SupervisionStrategy`,死讯经 stop reason 落 Supervisor。

**D4 fail-fast 有界信箱(雷②定案)。** 有界信箱,**满即失败**、不背压等待
(守 D6 现语义,spec "Actor participation path")。kameo bounded mailbox 的
默认 `send()` 是 await 背压 —— 实现必须走 try-send 语义;若 kameo 0.22 无
等价 try 出口,actor 壳退回自持 `mpsc` 信箱 + 手写任务循环(执行模型不变,
仍是"信箱 + 顺序执行流")。验收测试钉死"满即失败、不等待"。

**D5 VM actor 三态出口(模板核心)。**
- **快照**:版本化 `Arc<Snapshot>` + 单调版本号,发布端原子换;读者无锁,
  render 不阻塞。
- **命令**:一切非只读意图入信箱,单写者处理(GUI 不碰服务,出站由 actor
  ask 服务)。
- **效果**:域侧需要界面做的动作发效果消息,主线程执行;actor 不持 gpui 句柄。

**D6 wake 协议 = 前台任务 + 版本号两道门。**
watcher(`cx.spawn` 前台任务 + `background_executor().timer` 周期查版本)
发现 `version > painted` → `notify`;render 记所绘快照版本为已绘版本。
选定时自查而非通道唤醒的理由:gpui test scheduler 禁止后台线程唤醒前台任务
(pi-shell-rs 实测 panic),定时查版本可用 `advance_clock` 确定性驱动;相位
≤ 一个查检间隔(初值 16ms,允许验收后调整)。清位式标志禁止出现在版本传递
路径上(spec 场景 "A version that lands between wake and paint is not lost")。
先例:`src/log_viewer/mod.rs` 的 `_poll` 任务。

**D7 AssetServiceActor = 状态机原样搬壳。**
typed Message 与契约同居 `asset-service::contract`(kind 语义一一映射,
DTO 不变);枚举链 `spawn_task → spawn_blocking → 回投自己` 保留,回投改
actor 自身信箱消息;supersede `seq` 令牌、`generation`、签名短路语义不变;
watch 握手 = 记订阅者 `ActorRef` 替代 `Route::Instance(watcher)`。

**D8 GUI 接线。** `AppAssetHost` 窄缝实现改走 AssetVM 命令出口(⟳/开签/
焦点归还语义不变);`sync_asset_registration` 改 ask future(成功/失败回显);
`notify_panels` 的 asset 分支退役(watcher 取代);`domain_handles.asset`
改快照读口(两态 cfg 分流随退役)。

**D9 薄观测口随试点补齐。** actor 面的投递失败/ask 超时/信箱深度 →
`logging` 落日志 + `BusHealthVM` 采样(debug 签总线健康语义等价、来源换位),
不留暗账。

**D10 测试策略。** 状态机纯核测试保持"喂消息、断状态"形态;kameo 驱动 +
`advance_clock`;`offload_tests` 保留并补一条"枚举不在 actor 执行流";wake
竞态必测(版本在 wake 与 paint 之间落地不丢);bin 侧集成测试改 actor 驱动。

**D11 生命周期接缝不动。** asset 实例的 Supervisor 状态机与 StateChange
事件仍走既有通路(`service-lifecycle` 零改动);本票只改数据/控制消息的道。

### 实施补记（apply 期定案，不改行为合同）

- **句柄通道（D7/D11 接缝落形）**：`Messaging::attach_actor`（默认 no-op）+
  `ServiceManager::actor_handle::<A>(id)` 每实例槽 —— VM 装配期直注服务
  句柄，**无进程级全局表**（并行测试零串扰）；实例重建经 STATE_CHANGE→
  Available 臂 `AssetDomain::set_service` 换绑（typed 消息，幂等）。
- **register 自愈从"每泵拍"改 VM 自持定时**（`VM_RETRY_DELAY = 50ms`
  tell-after）：入站三源之一的"自持定时"兑现；GUI 侧仅保留"投递即败不记
  last_handoff"的旧纪律。
- **测试缝 feature 化**：`asset-service/crash-probe`（崩溃注入钉）与
  `asset-service/vm-bridge`（裸起服务 actor 供 VM 单测）—— 生产边零表面；
  cfg(test) 不穿 crate 边界，故用 feature 点亮（service-manager / 
  view-model-layer 的 dev 边）。
- **目录模板定案（一个域 = 三块, 后续六域照抄）**：`asset-service/src/` 下
  `service/`（actor + 工厂/适配壳 + enumerate/filter + 测试组）、`vm/`（域
  actor + `AssetDomain` handle + 快照/效果/计数, **vm 从 view-model-layer 搬回
  域 crate**）、`view/`（`AssetOverview` 面板, 原 `panel/` 更名）；
  `contract.rs` 留 crate 根 = 三方共享词汇。依赖方向 `vm → service + contract`、
  `view → contract`、`service → contract`, service 不认识 vm。vml 侧退化为
  再导出（主 crate 读口路径不变, types 门面纪律保持）；vm 测试缝随同 crate
  化退回 `cfg(test)`（`vm-bridge` feature 删除; `crash-probe` 保留——
  service-manager 跨 crate 仍需）。
- **泵滞后断言换代**：`notifications_during_inflight` 的"代数不动"原断言
  吃的是旧 B4 排队运气；wake 协议下推送直达，改为"窗口内至多清场+落地
  两版、枚举启动数恰 1"（spec 语义不变，判据换到可观测面）。

## Risks / Trade-offs

- [wake 竞态:清位丢更新] → 版本号两道门 + 竞态用例(D6/spec 场景)。
- [kameo 有界信箱是背压不是 fail-fast] → D4 的 try-send 验证任务在前,
  语义不符即退自持信箱;测试钉"满即失败、不等待"。
- [双机制共存期硬化成常态] → 机制边界跟域走(一域一机制,无混用函数);
  迁移表进 proposal,阶段 4 删旧总线;code review 按表核对。
- [观测缺口(asset 绕过 Router 后死信/追踪失效)] → D9 薄观测口进本票必做。
- [共享 runtime 排队] → 枚举离载纪律不变;新增阻塞活一律 spawn_blocking。
- [register 触发仍受 pump 相位] → 已知限制:solution 域未迁移,
  `sync_asset_registration` 的触发节奏仍随泵;solution 迁移后自然消除。
- [TabsVM 将来迁移的回边竞态(集合对差误摘新签)] → 本票不动 TabsVM;
  事件化协议留待该迁移票,已在探索记录留痕。

## Migration Plan

1. actor 基座与 fail-fast 语义验证(D4 出口先行探明)。
2. AssetServiceActor 落地,旧 `AssetService` 入口(`submit_asset_*` 的服务侧
   链)退役;GUI 旧桥的 asset 分支同票拆除。
3. AssetVMActor + wake + 效果消息接线,验收链 1 样本。
4. 回滚 = revert 本 change(旧通路代码随票拆除,revert 即整体回退);其余
   六域全程在旧通路上,不受本票影响。
5. 后续票按 D1 迁移表推进;阶段 4 统一删除 Router/Instances/driver/Listener
   大杂烩并收口 `service-routing`。

## Open Questions

- asset 实例的 StateChange 事件在**阶段 4**(Router 删除)后的承载形态 ——
  由阶段 4 的 change 决定,本票走既有通路(D11),不影响本票构建内容。
- wake 查检间隔的最终数值(初值 16ms)— 验收后调参,不影响行为合同与任务结构。
