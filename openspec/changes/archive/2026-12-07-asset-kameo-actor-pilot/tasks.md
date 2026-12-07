# Tasks

## 1. actor 基座:fail-fast 信箱 + 监督接线

- [x] 1.1 探明 kameo 0.22.2 有界信箱的 try-send 出口(design D4);若无等价
      语义则定案退自持 `mpsc` 信箱 + 任务循环。验证:单元测试"信箱满即失败、
      调用方不等待"通过(该测试即 fail-fast 语义的钉子)
- [x] 1.2 actor 壳监督接线:kameo 不挂任何 `SupervisionStrategy`,actor 死讯
      (stop reason)上报 Supervisor。验证:崩溃注入用例 —— 实例态落 `error`
      且不自动重启(D3 / service-lifecycle "Supervisor-only recovery" 语义)
- [x] 1.3 typed 消息面落 `asset-service::contract`(kind↔Message 映射,DTO
      不变)。验证:`cargo test -p asset-service` 既有契约测试绿,消息编译期
      覆盖 register/refresh/action/watch 与回执族

## 2. AssetServiceActor(状态机搬壳)

- [x] 2.1 `AssetService` 状态机原样搬入 actor 壳:typed 入口
      (register/refresh/action/watch)、签名短路、`generation` 语义不变。
      验证:既有纯核测试改消息驱动复跑全绿(含"签名未变不发布""空/降级态")
- [x] 2.2 枚举链改造:`spawn_blocking` 离载 + 结果回投自身信箱 + supersede
      `seq` 令牌丢弃语义不变。验证:`offload_tests` 保留且新增断言"枚举不在
      actor 执行流"(fs 线程 id ≠ actor 执行流)全绿
- [x] 2.3 watch = 记订阅者 `ActorRef`,发布 = tell 订阅者、无订阅者不发。
      验证:订阅/重复订阅/无订阅者三个用例绿
- [x] 2.4 旧 Envelope 入口对 asset 域退役(`submit_asset_*` 服务侧链、
      KIND 常量消费)。验证:全仓 grep 无 asset 域 Envelope 收发残留,
      `cargo build --workspace` 绿

## 3. AssetVMActor(模板核心:三态出口)

- [x] 3.1 三态出口:版本化 `Arc<Snapshot>` 原子发布 + 命令信箱 + 效果消息
      队列(design D5)。验证:快照版本单调递增、读者无锁读口、效果消息不持
      gpui 句柄(类型层)用例绿
- [x] 3.2 服务推送聚合:命令出站 ask 服务(超时点名回显)、推送入站落快照。
      验证:register→快照版本 +1、ask 超时→效果消息带失败点名,两用例绿
- [x] 3.3 wake 协议 + 版本号两道门(design D6)。验证:竞态用例绿 —— 版本在
      wake 决策与 paint 之间落地时不丢更新、无需二次唤醒(spec 场景
      "A version that lands between wake and paint is not lost")
- [x] 3.4 纯核无窗测试形态保留。验证:无 gpui 环境下"喂消息、推时钟、断快照"
      跑通(view-model-layer spec 场景 "Domain logic is testable without a window")

## 4. GUI 接线

- [x] 4.1 watcher 前台任务(`cx.spawn` + `background_executor().timer`,
      `advance_clock` 可驱动)。验证:版本翻转 → 恰一次 notify;同间隔多版本
      合并一次重绘(burst 合并用例)绿
- [x] 4.2 `AssetOverview` 改快照读 + 命令出口(`AppAssetHost` 实现走 VM 命令,
      面板零服务触碰)。验证:面板行为回归绿 —— 展开态保留、隐藏零工作、
      代数 O(1) 早退、左键开签/右键菜单/⟳ 语义不变
- [x] 4.3 `sync_asset_registration` 改 ask future;`notify_panels` 的 asset
      分支退役;`domain_handles` 的 asset 句柄改快照读口。验证:打开 workspace
      → 注册 → 树上屏的集成测试绿;全仓 grep 无 `notify_panels` asset 残留

## 5. 观测口(薄,必做)

- [x] 5.1 actor 投递失败 / ask 超时 / 信箱深度 → `logging` 落日志 +
      `BusHealthVM` 采样(design D9)。验证:故障注入用例 —— 日志面与
      bus_health 采样均可见该失败,debug 签读数语义等价

## 6. 链路验收(集成检查)

- [x] 6.1 链 1 样本:服务推达到面板上屏的相位开销 ≤ 一个 wake 查检间隔
      (design D6 初值 16ms)。验证:计时断言或 headed 手动验收记录进 change
- [x] 6.2 行为不变回归:`asset-service`/`asset-overview` 既有 spec 场景对应
      测试与 `cargo test --workspace` 全绿
- [x] 6.3 fail-fast 整合验证:信箱满即失败、不等待、失败点名回显(跨 1.1/
      2.4/3.2 的端到端钉子)。验证:一条端到端用例覆盖"满 → 失败 → 用户可见"

## Workflow follow-up

- 归档时同步主 specs(`view-model-layer`、`service-routing` 的 delta 并入);
  阶段 2-4 按 design D1 迁移表另行立票。
