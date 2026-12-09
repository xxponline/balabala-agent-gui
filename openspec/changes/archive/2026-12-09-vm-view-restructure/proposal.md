# Proposal: vm-view-restructure

## Why

`service_layer` 是总线时代的命名遗孤：glossary 命名纪律里 `-layer` 后缀的定义
要素（自建 listener、自 pump、不由 manager 装载）已随 Envelope/Router/vml 全
数退役，它描述的拓扑「GUI → 薄壳转发 → Router → services」不复存在。今天这个
struct 按 view-model spec 四区标准跨区混装（bootstrap 装配 + 域句柄聚合属域模
型区，pump/效果落地属界面区），且门面是漏的（app.rs 217 处调用里 `workspace`
/`sessions` 等大量直接掏字段）。同时主 crate `src/` 是全仓唯一未按 crates 既成
惯例（`vm/` + `view/` + `contract.rs`）组织的目录；`BusHealthVM` 混装两个互不
相干的职责（notice 停车场 + 采样快照），名字还是随总线死掉的「总线健康」。

## What Changes

- **`src/` 归位四区目标树**（行为保持，纯搬家）：
  - `src/vm/`（域模型区）：装配 struct、域句柄、GUI 纯态 VM、登记件、actor 运行时
  - `src/view/`（界面区）：`shell/` `center/` `debug/` `settings/` `log_viewer/`
    `solution_config/` `menu.rs` `console_surface.rs`
  - `src/host/`（宿主能力区）、`src/launcher/`（Launcher 门）已成区，归位收口
- **`ServiceLayer` 概念消解**：拆入 `src/vm/`，装配 struct 改名 **`Domains`**
  （`Domains::bootstrap()`），`-layer` 遗孤出清；pump/dispatch 留在装配 struct
  上（逻辑属界面区拍，注释注明），不随名字搬家
- **`BusHealthVM` 拆分（A 案）**：
  - notice 停车场（`queue` + 红条显示位 `notice`）→ `vm/notice.rs` 的 `NoticeVM`
  - 采样快照（threads/dropped_frames/sessions/actor_counts/env_sampled/states）
    → `vm/metrics.rs` 的 `MetricsVM`；`states` 今日只写不读（退役指标行不渲染，
    粮草留给后续「服务状态页」GUI spec change，6.2 验收边界既定），照搬并注明
- **`theme_preference.rs` 拆半**：`ThemePreference`/`ThemePrefVM` → `vm/theme_pref.rs`
  （GUI 纯态域，spec 既定分界：不上 actor）；`load_at`/`save_at` IO 半边 → `host/`
- **`domain_shells.rs` 退役陈列消解**：存世测试并入 `vm/` 测试面，模块删除
- **无 spec 级行为变更**（纯结构票，行为保真）→ `skip_specs: true`
- 顺手出清：`Docs/glossary.md` 命名纪律的 `-layer` 条目随消解改注

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

（无 —— 纯重构，行为保真。四区分界与「GUI 纯态域住主线程实体、服务域住域
actor」的分野已由 `view-model` 现行 spec 钉死，本票是代码向 spec 对齐，不改
需求。）

## Impact

- **代码**：`src/` 全域路径重排；`ServiceLayer` → `Domains` 改名（app.rs 约
  217 处调用点及测试面机械改）；`bus_health.rs`（230 行）一分为二；
  `theme_preference.rs` 拆两半
- **文档**：`Docs/glossary.md`（`-layer` 命名纪律条目）
- **不碰**：`app.rs` 留根（窗口根/composition root；glossary 待定的「Workbench
  实体」窗口根再拆是另一张票）；`project_model/` 本轮不动（vm/host 混居，归位
  牵扯 workspace-service 缝，宜单议）；`crates/` 零改动；行为零变化
