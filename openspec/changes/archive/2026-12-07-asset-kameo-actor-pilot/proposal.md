# Proposal

## Why

数据域的每一条服务消息今天都要交"相位税":落 `Listener` 排队等 50ms 泵拍、进
`InboundBatch` 八桶、走 `dispatch` 唯一分发臂、写 gpui 实体壳、再广播
`notify_panels` —— 从服务推达到面板上屏最多白等 100ms,而这套机制的维护面
(Router corr 台账、死信/追踪、driver 循环、Instances/Participant 表、九个 VM
的 pending 台账与 route_error 试配)全是与 kameo 0.22(已在编译面)重叠的自定义
消息基建。探索期已逐条验证:唤醒相位、实体壳租约纪律、跨线程读状态三大痛点,
根因是"域状态被绑在 GUI 主线程 + 自研消息管线"。Asset 域依赖最少(无跨服务
调用、枚举离载纪律已钉、面板单一、测试现成),是把"域对象 = kameo actor"这条路
走通并定型模板的最低风险试点。

## What Changes

- **Asset 域整对迁移 kameo actor**(试点范围,其余六域不动):
  - `AssetService` → `AssetServiceActor`:状态机原样搬入 actor 壳;typed
    Message(`register`/`refresh`/`action`/`watch` 等)替代 Envelope+kind;
    **有界信箱 fail-fast**(满即失败,不背压等待 —— 沿用 D6 语义);ask 改
    future 直答,corr 台账对本域退役;枚举 `spawn_blocking` 离载纪律不变。
  - `AssetVM` → `AssetVMActor`:九域里第一个 VM actor(模板)。**单写者逻辑
    线程**(写只在自身信箱顺序执行流);出口 = 版本化 `Arc<Snapshot>` 原子发布
    + 效果消息队列;入站 = GUI 命令 + 服务推送 + 自持定时。
- **GUI 侧 wake+snapshot 协议落地**(替代 notify 广播):`AssetOverview` 只读
  快照(render 无锁,版本号两道门比对);前台 watcher 任务(定时查版本 →
  `notify`)替代 `notify_panels` 对本域的广播;⟳/动作经 VM 命令出口,GUI 不再
  直接 submit 服务。
- **监督分工定案**:kameo 自动重启禁用,actor 崩溃只上报 Supervisor(唯一恢复
  权威,D7 语义不变)。
- **薄观测口随试点补齐**:actor 面的失败/超时/信箱深度接日志面 + BusHealthVM
  采样(不留暗账)。
- **迁移阶段表写死**(本次只做阶段 1):asset → lua/cpp → missive/config/
  bus_health → solution → agent/sessions(最后,attach/焦点/数据面豁免最脆);
  阶段 4 删除 Router/Instances/driver/InboundBatch/dispatch 大杂烩。
- **BREAKING**(进程内接口,无用户可见行为变化):asset 域退出 Envelope/Router
  通路;`submit_asset_*` 与 `dispatch` 的 asset 分支、AssetVM 实体壳对该域退役。

## Capabilities

### New Capabilities

(无 —— actor 参与语义并入既有 `service-routing` 的演进,不另立近义能力。)

### Modified Capabilities

- `view-model-layer`:域 view-model 的形态条款换代 —— "gpui 实体壳桥接"改为
  "域 actor"(单写者逻辑执行流、版本化快照发布、效果消息、wake 协议);
  "同线程同节拍、分界不在线程"的四分区措辞改为按线程归区(worker = 状态与写,
  主线程 = 效果应用与渲染);"域翻转只醒本域订阅者"与 burst 合并语义改由
  快照版本 + 定向 wake 兑现(合并单位从 pump tick 改为 wake 间隔);pump
  tick 相关措辞(无 IO 断言、调试面"经 pump 刷新")对迁移域退役。
- `service-routing`:引入 actor 参与通路作为迁移期与 Envelope/Router 对等的
  消息路径 —— typed actor 消息、有界 fail-fast 信箱、future ask + 调用方超时,
  保障与 Router 通路等价(fail-fast、类型化载荷、错误可回显);"全部消息走统一
  信封过 Router"的对等条款与"宿主拉模式 mailbox 轮询"条款的作用域收窄到
  Envelope 通路参与者;无回调纪律延续(wake 是共享通道 + 前台任务自查,不是
  回调)。

## Impact

- **代码**:
  - `crates/asset-service`:域内**三块目录** `service/`(actor 壳 + 枚举/过滤)、
    `vm/`(域 actor, 模板落点)、`view/`(面板, 原 `panel/`);`contract.rs` 留根
    作三方共享词汇;出站窄缝(`AssetHost`)实现改走 VM 命令出口。
  - `crates/view-model-layer`:AssetVM 迁出实体壳**并迁回域 crate 的 vm 块**
    (本 crate 再导出保读口路径);`InboundBatch`/dispatch 的 asset 桶对该域退役。
  - `src/`:`app.rs` 的 `poll_sessions`/`notify_panels`/`sync_asset_registration`
    asset 分支改 wake+命令;`domain_handles` 的 asset 句柄改快照口。
  - 观测:debug 签总线健康面的 asset 计数经薄观测口(语义等价,来源换位)。
- **依赖**:`kameo = "0.22.2"` 从业务编译面升为业务执行面(已在依赖内,同源
  同编译单元);`service-manager` 对 asset 域的数据通路不再参与(生命周期状态
  机仍经 Supervisor,状态翻转事件仍走既有通路)。
- **测试**:asset `offload_tests` 保留;asset 面板/bin 侧集成测试改 actor 驱动
  (`advance_clock` 驱动 wake,测试确定性按探索期定案);其余域测试不动。
- **风险与守则**:双机制共存是**有期限过渡**(阶段表钉死);旧 Router 通路在
  迁移期内是其余六域的活参照物;新协议(wake 竞态、效果时序、监督分工)的学费
  只在 asset 一域交。
- **不动**:其余六域、GUI 旧桥(除 asset 分支)、插件装载/指纹/契约单例、
  `AgentTerminal` 高速信道豁免、TabsVM/对齐(回边事件化留待 TabsVM 迁移票)。
- **后续票**:阶段 2-4 按迁移表推进;Router/Instances/driver/Listener 大杂烩
  在阶段 4 整体删除,`service-routing` 的全面重写也在阶段 4 收口。
