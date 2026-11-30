# Design

## Context

- 现状管线与目标形态的对比、上游能力盘点见 proposal Why；远期规划
  `Docs/future-agent-terminal-native-rpc.md`（2026-11-19 决策"近期不做"）
  的触发条件"pi 侧主动推力"已由上游 `gpui-support` 模式达成，本变更即
  该文档 §2 目标的落地（§6 预估的"工作量主体"已由上游承担）。
- 上游前置：`../pi-shell-rs` 两个 change（`add-host-embed` 提供
  `from_parts` 构造与 liveness 观察口；`add-output-area-selection` 提供
  输出区选区全覆盖）——归档发版是本变更的硬前置，pin 跟进后开工。
- 在途冲突：`add-theme-preference`（8/9）改 `theming` requirement 1 与
  `app-menu-bar`，本变更改 theming 其余三条——不同 requirement、delta
  文件无交叠，但**归档顺序须在它之后**（见 Migration Plan）。
- 本仓约束：服务经 `service_core::Service` 契约出厂、GUI 是唯一
  `Listener`（service-routing：参与者平权、envelope 单通道）；kameo 此前
  不进宿主编译面（Cargo.toml D11 注记）。

## Goals / Non-Goals

**Goals:**
- 控制台渲染换代为原生组件，删 ANSI/vt100/cell 网格整层。
- 会话所有权定型在服务侧，组件为可销毁可重连视图。
- 控制面/数据面分域：envelope 跑低频控制，kameo 直连跑高频数据。
- 切换零成本（常驻组件）、重连可恢复（恢复链）。
- agent-shell/theming 规格 delta 与实现同步落地。

**Non-Goals:**
- 不做 ANSI 管线的双轨共存/回退开关（直接替换，A 方案已定）。
- 不恢复第四类客户端态（草稿/队列/滚动/展开——已定不恢复）。
- 不改上游组件的渲染语义与键位语义（消费方，不开语义缝）。
- 不动 `add-theme-preference` 的在途工作；不提前同步 theming delta。
- 不做多组件同会话（1:1 配对为当前口径；多视图是将来需求）。

## Decisions

### D1 直接替换，不留双轨（对应探索 F2=A）

- **选定**：一次切换删除 `agent-service/src/terminal/mod.rs`（3156 行
  vt100/网格/选区/度量）、`shell.rs` ANSI drain、FrameBytes/input/resize/
  theme 消息族。
- **替代（否决）**：特性开关双轨——两套渲染并存意味着选区/焦点/主题
  三套行为各自维护，规格 delta 也无法收敛（同一批 requirement 要写两种
  机制）；上游 embed/ANSI 管线继续在上游存在，回退 = pin 退回旧 rev。

### D2 服务侧持有 RpcSession（对应 F1）

- AgentEntity（服务会话句柄）持有 `RpcSession`：spawn/probe/shutdown
  归服务，`close = io.shutdown()` 语义与现规格一致（Manual session close
  不变）。组件经 `from_parts` 拿三件 Clone 值，**不接管生死**。
- **依据**：探索中"断开与 UI 关联后继续执行"场景反证——组件持有则
  Drop 杀 pi，场景不成立；常驻组件 + 重连恢复也依赖会话跨组件存活。
- **替代（否决）**：组件按值持有（上游 `new()` 形态）——只适用独立窗口。

### D3 分域通信：控制面 envelope、数据面 kameo 直连（对应探索 F5）

```
pi <-> RpcClient <-> RpcActor --扇出--> 组件 Receiver   (数据面, 直连)
                        ^                                 零 envelope 跳
AgentService 持 RpcSession, 观察 liveness 位
   ^                       |
   |  envelope 总线: create/attach/close/sessions_changed/徽章
   v                       v
GUI (侧边栏/菜单/焦点)     组件实体
```

- **依据**：envelope 的 `tell` 是**有损语义**（出口满丢弃+计数，为
  "帧自含状态、丢拍无害"设计）；会话事件是**有状态增量**，丢一条 =
  transcript 永久缺块。把事件流倒进 envelope = 为一条流改总线。组件内部
  泵（std mpsc → tokio → gpui 攒批）已是事件流的正确语义。
- **按键同理**：组件在 GUI 主线程、直持 `CommandSender`，绕 envelope
  一圈是纯延迟（编辑全在组件本地，出站只有 prompt/abort 等低频语义动作）。
- **替代（否决）**：全流量走总线（"快速流量线"方案）——需给 envelope
  加无损 topic 路由 + 50ms 泵出局热路径，总线级改造换来的只是形式统一；
  kameo `subscribe()` 已提供多订阅扇出，观测需求由 D4 满足。

### D4 attach 地址登记 + Shape 2 接线（对应探索 F4/Shape 2）

```
GUI: 建组件实体 + TerminalSink actor
  -> attach ask {session_id, ActorRef<TerminalSink>}   (envelope, 控制面)
Service: 配对表 id -> actor_ref
  - 已有活配对 -> 拒绝并点名; 陈旧配对 -> 替换
  -> AttachOk { rpc_actor: ActorRef<RpcActor>, commander, probe }  (全 Clone)
GUI: 组件 cx.spawn 自订阅 -> 起归约泵 -> 挂 dock -> focus
```

- **登记走 envelope**（地址是本币：`on_watch` 前例、`Route::Instance`），
  **数据面不走**（Shape 2：组件自订阅，事件路径与现行 `take_events`
  同构、零额外跳）。
- 回执全 Clone → 无一次性 take 语义、可重发——探索期的
  `Arc<Mutex<Option<..>>>` hack 不需要了。
- `TerminalSink` 在 Shape 2 中是**纯身份**：配对表条目、1:1 执法、
  死亡探测（陈旧配对清理；S2 结论：表存 Weak、强引用留 GUI 映射表
  ——见 D12）。落点 = 本仓 agent-service（上游无此概念；kameo Actor
  依赖使 service-core 零依赖面不适用）。
- **替代（否决）**：Shape 1（服务起桥接转发事件到 sink）——多 2 个队列
  跳变、服务每会话养桥接任务；其独有收益（tap 观测）由"服务自持
  liveness 观察"覆盖即可。

### D5 切换 = 常驻组件指针挪动；重连 = 恢复链

- **切换**（高频）：`HashMap<SessionId, Entity<GPUIAgentTerminal>>` 常驻，
  active 挪可见性——零拔线、零重放、零竞态。后台组件 reduce 泵照跑，
  回前台即新鲜。
- **重连**（低频）：组件死而会话存续 → 新组件 attach 后跑
  `get_state` + `get_messages` 全量重建（上游切换链后半段，现成）。
- **恢复矩阵**（已定）：快照恢复（全部历史）/ 事件自愈
  （`message_end` 带全量内容，漏 delta 覆写）/ 第四类有意丢失。
- **R1 竞态**：恢复链应答与在途事件分两通道，无顺序保证——快照后脚到
  的旧 delta 可能落在快照上，下次 `message_end` 自愈。上游切换链同款
  窗口在生产运行；本仓集成测试钉"流式中重连"场景。
- **注入载体（实施期定，已定 B）**：上游无宿主形态的整快照注入口——
  `from_parts` 只收探活、`load_messages` 只在组件私有回报通道内可达，
  逐事件重放做不到幂等且重建不了 bash 历史条目。已上游开缝：
  `GPUIAgentTerminal::restore_messages`（`add-host-restore-entry`，
  pin `b9d7912`；切换链 `AsyncKind::Messages` 臂同源 + 工具卡展开表
  叠加复位）。链序：attach 回执 → `get_state`（挂载前取新探活，上游
  D1 口径）→ `from_parts` 建订阅挂载 → `get_messages` →
  `restore_messages`（订阅先于快照 fetch——R1 口径）。

### D6 徽章三态换源：liveness 观察口

- 服务不再从 drain 字节观测状态，改读上游 `liveness()` 三原子位：
  `Starting` = spawn 成功未见事件、`Running` = 已见事件、
  `Exited` = 已关闭或进程终止。
- 服务**不订阅数据面**（D3 分域）；liveness 是纯读，不产生订阅方。

### D7 选区换代：框架窗口级选区（(ii) 口径）

- 拖选/跨条目/`Cmd+C` 全走 `gpui-base` 窗口选区体系（`TextSelection` +
  Root `Copy` action）；覆盖范围 = 消息文本 + 工具卡 + `!bash` + 通知
  （上游 `add-output-area-selection` 补齐后者）。
- 本仓 4 条选区 requirement 按框架机制改写（scenario 名保持——archive
  约束），cell 坐标选区/漂移哨兵测试删除，行为测试换底座重钉
  （拖选 → Cmd+C → 剪贴板内容断言）。
- **Cmd+C 归属**：保留本仓 `TerminalCopy` action（菜单 Edit>Copy 链、
  `copy_availability_follows_selection` 已测），读源改为框架选区
  `TextSelection::selected_text`；不引框架 Root 的 `Copy` action 双通路。

### D8 kameo 进宿主编译面——推翻 D11 注记

- `gpui-support` 使 `RpcSession`（持 `ActorRef`）进 agent-service 编译面；
  kameo 0.22.2 与 service-manager 同版本同 workspace，tokio 已在
  （agent-service 依赖），无版本冲突、无第二运行时（pi-shell-rs 自建
  进程级 runtime，惰性单例）。
- **Cargo.toml "kameo 不在宿主侧" 注记随本变更删除**，边界改述为：
  "kameo 不由宿主直接驱动业务——宿主业务仍走 envelope；kameo 类型仅
  作为 pi-shell-rs 数据面句柄穿过"。
- service-routing "参与者平权"不受损：宿主业务消息仍全走 envelope，
  数据面是组件与 pi 的直连会话流，不是第三类业务通道。

### D9 主题：组件随框架全局 Theme，TuiTheme 注入路径作废

- GPUI 组件读 gpui_kit 全局 Theme → 本仓主题偏好（含在途
  add-theme-preference 的三态）**天然同步**到控制台，无需注入。
- `ThemeReq`/`set_theme`/服务侧主题快照整族退役；theming delta：
  REMOVED 两条（网格默认色/ANSI 调色板）、RENAMED+MODIFIED 一条
  （注入 → 全局主题）。

### D10 焦点与 IME：组件焦点句柄接线

- 一步焦点规格保留，机制换为：选中会话 → `component.input_focus()
  .focus(window, cx)`，IME 归属随焦点（gpui 焦点环）。
- 组件按键拦截是焦点门控的（`intercept_keystrokes` +
  `focus.is_focused`），不抢宿主全局键——菜单/快捷键行为不变。

### D11 依赖与版本

- `pi-shell-rs = { git = ..., features = ["gpui-support"] }`；
  gpui-kit 上游钉 `=0.9.0` 与本仓 0.9.0 配对（上游 Cargo.toml 已注明
  0.9.1 链冲突）；kameo/tokio 无新增下载面。

### D12 Spike 清单（实现前验证，非设计缺口）

```
S1  kameo ActorRef 死亡探测 API (tell err / is_alive / watch)
    -> 决定配对表陈旧项清理时机
S2  gpui 实体 Drop -> TerminalSink actor stop 的绑定方式
    -> 死亡信号来源
S3  kameo tell 自 gpui 主线程发起可行性 (或上游同步包装)
    -> 组件自订阅实现方式; 服务侧 liveness 走纯读口则不受此影响
S4  ActorRef/Receiver 过 Payload::Typed 编译验证 (应为 Send+Sync)
S5  "流式中重连"双通道重排竞态 -> 集成测试钉死 (R1, D5)
S6  create 阻塞 15s 停摆 = 现状同款 (EmbeddedApp::spawn 今天也阻塞),
    非回归, 记录即可
```

**S1-S4 结论（task 2.1 已验；`crates/agent-service/tests/embed_spikes.rs`
可执行钉死，后续 attach/配对表实现直接依赖以下语义）：**

- **S1 ✅**：kameo0.22 无 watch/monitor API。可用面 = `is_alive()` 同步
  探针 + 死后 tell 死信号（实测：`stop_gracefully` 后 mailbox 已停接 →
  `ActorNotRunning`；`kill`/abort 路径才是 `ActorStopped`——**两者均按死
  处理，判定以 `is_alive()` 为准，不依赖 tell 错误型**）+
  `stop_gracefully`/`kill` 主动停。→ **配对表陈旧清理 = attach 时惰性
  `is_alive()` 探测**（陈旧→替换，D4 时机落点）。
- **S2 ✅**：kameo **RAII 语义**（`downgrade` 文档、实测）：最后一个强
  `ActorRef` 脱落即停 actor，`WeakActorRef::upgrade()` 归 `None`。→
  **绑定 = 配对表存 `WeakActorRef`、强引用住 GUI 映射表项**（关签/表项
  移除 → 强引用脱落 → actor 自停）——无需给上游 `GPUIAgentTerminal` 加
  Drop 钩子（上游类型不可扩展；gpui `Context::on_drop` 返回 Deferred 的
  语义绕，弃）。
- **S3 ✅**：`tell().blocking_send()` 在未 enter runtime 的普通线程可行
  （gpui 更新线程同型；上游 `from_parts` 生产路径同款）。→ **约束：
  attach/组件构造停在 gpui 更新线程，不得移入 async 任务**（runtime 内
  调 blocking_send 会 panic）。
- **S4 ✅**：回执三件 `ActorRef<RpcActor>` / `CommandSender` /
  `serde_json::Value` 满足 `Payload::Typed`（Any+Send+Sync）。
  `Receiver<ClientEvent>` **非 Sync** 过不了 Payload → **事件订阅不走
  envelope**（D4 分域；与上游 `actor.tell(Subscribe)` 形态一致）。
- **S4b（task 2.4 实施中发现）**：同根问题的另一面——`RpcSession` 含
  事件 `Receiver` → **本体 `!Sync`**，而 `SessionIo: Send + Sync`。处置：
  `RpcSessionIo` 以 `Mutex<RpcSession>` 包裹（`T: Send` 即 `Sync`，方法
  短临界区无重入；Drop 随 Mutex 内值回收 → pi 回收语义不变）。
```

## Risks / Trade-offs

- [上游两 change 未归档, pin 无法跟进] → 本变更 tasks 以上游归档为
  第一道门; 开工前跑 `openspec list` 确认上游状态。
- [选区 (ii) 依赖上游元素替换, 上游进度不受本仓控制] → 上游 change
  已立（本对话创建）, 归档顺序: 上游先、本仓后; 若上游延期, 本变更
  可先落渲染换代、选区 delta 随后同步（两块独立）。
- [双通道竞态产生瞬时幽灵块] → R1 自愈路径 + 集成测试; 记录为已知
  瞬态, 不做屏障同步（上游同款窗口在产）。
- [3156 行删除的回归面] → 保留行为的 13 条 requirement 场景是回归网;
  删除项各有 Migration 指向; 双特性矩阵 + 菜单/焦点/侧边栏既有测试。
- [kameo/第二运行时引入的线程面] → 上游自建 runtime 惰性单例（已有
  设计）; spike S3 验证主线程交互; 无同步阻塞点进 UI 热路径。
- [常驻组件的内存（每会话全 transcript）] → 每会话本就有 pi 子进程,
  组件 RAM 是零头; 量级上限 = 会话数 = pi 进程数, 非独立风险。

## Migration Plan

1. **门 1**：上游 `add-host-embed` + `add-output-area-selection`
   归档发版 → 本仓 `cargo update -p pi-shell-rs` + 开
   `gpui-support` feature，编译通过（此时旧管线仍在，行为不变）。
2. **门 2**：在途 `add-theme-preference` 归档 → 解除 theming delta 的
   归档顺序约束。
3. **实施**：按 tasks 分组换代（绑定/接线 → 删旧层 → 规格测试换底座）。
4. **回滚**：pin 退回旧 rev 即整体回退（无数据迁移、无状态残留）；
   本变更不改 envelope 协议与服务注册表持久形态。

## Open Questions

- `TerminalSink` 的类型落点：定义在本仓（agent-service contract 侧，
  服务与 GUI 同二进制可见）还是上游 `gpui_agent` 模块——S1/S2 spike
  后定；两者都不改规格与任务分解。
- attach 回执是否携带 probe（或组件经 `get_state` 自取）——上游
  `from_parts` 最终签名以上游 design 为准，本仓适配层吸收差异，
  不影响本变更结构。
