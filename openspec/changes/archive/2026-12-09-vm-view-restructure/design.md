# Design

## Context

动机见 proposal.md（Why）。本票的形状约束来自两条既有事实：

1. **view-model spec 的四区钉法**（*The main window world, the model world, the
   host capability and the launcher door are four zones*）：域模型区（各域单写
   者，禁触 gpui 句柄）/ 界面区 shell（主线程渲染、对齐、效果应用）/ 宿主能力
   区（无头可验 IO 出口）/ Launcher 门（不属界面区）。`host/mod.rs` 头注已有
   "物理归拢挂 glossary【待定】"的挂账——本票是四区物理化的先手。
2. **crates 既成惯例**：域 crate 一律 `contract.rs` + `service/` + `vm/` +
   `view/`（asset-kameo-actor-pilot 模板）。主 crate `src/` 是唯一法外之地。

现状盘点（exploration 结论，触点计数为实测）：`ServiceLayer`（1648 行）混装
装配/句柄聚合/泵/采样四事；app.rs 217 处调用过半穿门掏字段；`BusHealthVM`
两职责零耦合（互不读写）；`theme_preference.rs` vm/host 混居；`domain_shells.rs`
仅存退役陈列测试；`tabs_vm.rs` 整模块 dead_code 豁免（语义保真留待接线，注释
既定）。

## Goals / Non-Goals

**Goals:**

- `src/` 物理归位四区目标树，目录即区名（vm / view / host / launcher）
- `ServiceLayer` 概念消解：装配 struct 改名 `Domains`，旧名零残留
- `BusHealthVM` 一分为二，名实归位
- 全程**行为保持**：调用形（`foo(Some(cx))`/`foo(None)` 两态助手）、泵拍语义、
  测试断言口径零改写

**Non-Goals:**

- 不收紧门面：app.rs 直接掏域句柄字段的调用形照旧（只改路径不改结构）
- 不动 `project_model/`、`crates/`、`app.rs` 归属（见 Open Questions）
- 不接 `tabs_vm.rs` 死读消费方（"语义保真留待接线"是既定挂账，非本票）
- 不删 `states` 采样（见 D6）
- 不做 glossary 之外的文档重整

## Decisions

**D1 目标树 = 四区映射**（用户已裁定形状）：

```
src/
├── vm/                    域模型区
│   ├── mod.rs             装配 struct（原 service_layer.rs 主体）
│   ├── handles.rs         原 domain_handles.rs
│   ├── tabs.rs            原 tabs_vm.rs
│   ├── theme_pref.rs      ThemePreference + ThemePrefVM（原 theme_preference.rs 拆）
│   ├── notice.rs          NoticeVM  ┐ bus_health.rs 拆
│   ├── metrics.rs         MetricsVM ┘
│   ├── registry.rs        原 service_registry.rs
│   └── runtime.rs         原 actor_runtime.rs
├── view/                  界面区 shell
│   ├── shell/  center/  debug/  settings/  log_viewer/
│   ├── solution_config/  menu.rs  console_surface.rs
├── host/                  宿主能力区（+ theme_preference 的 load_at/save_at）
├── launcher/              Launcher 门（spec 钉明不属界面区，不动）
├── app.rs                 窗口根，留根
└── （domain_shells.rs 删除，测试并入 vm/ 测试面）
```

备选：只拆 `vm/`+`view/` 两目录、host/launcher 留原状——否决，四区是 spec
既有分类，半物理化留下的名实缝比不搬还糟。

**D2 装配 struct 改名 `Domains`**。候选对照：

| 候选 | 判 |
|---|---|
| `Domains`（选定） | `Domains::bootstrap()` / `app.domains.workspace_of(..)` 读得顺，中性、无区名复用 |
| `VmLayer` | 再造 `-layer` 新词——恰是要出清的死命名纪律 |
| `Workbench` | glossary 待定项已被「Workbench 实体（窗口根再拆）」占用 |
| 保留 `ServiceLayer` | 名字描述的拓扑已死（proposal Why） |

**D3 `BusHealthVM` 拆分走 A 案**：`NoticeVM { queue, notice }`（notice 链路，
spec 锚散在 node-actions/service-config，皆行为级无 VM 名，改名零 spec 触碰）
+ `MetricsVM { threads, dropped_frames, sessions, actor_counts, env_sampled,
states }`（debug-console 采样面）。备选 B（合装改名）/C（只钉注释）见讨论
记录——两半消费方、更新节奏、spec 归属全不相交，合装是给沉积层交保护费。
`ActorDomainCounts` 类型随 MetricsVM 走（现读者 `view::debug` threads_pipeline）。

**D4 GUI 纯态域不上 actor（终局分界，用户已裁定）**：`theme_pref` / notice /
metrics 属"无服务对面的界面偏好/布局域"，按 view-model spec SHALL 由主线程单
写者实体承载；两态 cfg（生产 `Entity<VM>` / 测试纯值）即 spec "pure core" 测试
缝的兑现，保持原样随迁。服务域六件继续住域 actor——本分界不再重开。

**D5 泵（pump/dispatch/sample_* 入泵口）留在装配 struct 上**。备选：物理挪
`view/` 以对齐 spec 语义归属——否决，它读写域句柄成串，挪动只搬家不减耦；以
注释注明"逻辑属界面区拍"替代。

**D6 `MetricsVM.states`（登记件快照）照搬不删**。今日只写不读（退役指标行不
渲染），但 service_layer.rs:13 头注明写"服务状态页 UX 留给后续 GUI spec
change（6.2 验收边界）"——删除等于偷偷缩既定范围。搬入 `metrics.rs` 并注明
"待服务状态页消费"。

**D7 `theme_preference.rs` 拆半**：纯数据/状态机（`ThemePreference`/
`ThemePrefVM`）→ `vm/theme_pref.rs`；磁盘 IO（`load_at`/`save_at`）→ `host/`
（host/mod.rs 点名住户，本来就是 host 区）。`resolve`/`apply` 吃 gpui 类型的
半边按原注释归属宿主侧，随 IO 半边走。

**D8 `domain_shells.rs` 消解**：文件自称"退役陈列"，唯一存世内容是 actor 隔离
+版本门的换代钉测试——并入 `vm/` 测试面（模块注释的钉法叙事随迁），模块删除。

## Risks / Trade-offs

- [全域移动/改名，编译面易碎] → 编译器全程导引；任务按"搬家→拆分→改名→
  消解"分批，每批 `cargo check`/`cargo test` 绿再进下一批；纯路径替换不改语义，
  revert 即整票回滚（无行为变更）。
- [217 处调用点 + 测试面机械改，量大] → `ServiceLayer`→`Domains` 可先以
  `pub type ServiceLayer = Domains;` 过渡、编译绿后出清旧名，避免巨型单步。
- [两态助手（`*_of`/`with_*_mut`）搬家易错] → 助手签名与 cfg 分流逐字保真，
  只动路径与类型名。
- [`metrics.rs`/`notice.rs` 命名与别处撞车] → 全仓 `notice`/`metrics` 词汇已
  通行（notice 链路、pipeline metrics），无同名模块；改名时全仓 grep 复核。
- [glossary `-layer` 条目改注引出误解] → 改注措辞标"已随 vm-view-restructure
  出清"，不删历史行（glossary 自身纪律：历史证据不回改）。

## Migration Plan

单 change 内分批实施，顺序即 tasks.md 批次：① 目录骨架搬家（纯移动+路径修
复）→ ② BusHealth 拆分与 theme_preference 拆半 → ③ `Domains` 改名（过渡别
名先行）→ ④ `domain_shells` 消解 + glossary 改注。每批全量测试绿；回滚 =
revert 对应批次提交。

## Open Questions

- `project_model/` 归位（vm/host 混居：数据模型 + host re-export 缝）——牵扯
  workspace-service 缝，宜单议单票。
- `hosts/` 目录定名（glossary【待定】：六条宿主适配器落点建议 `src/hosts/`）
  ——本票先落 `host/` 现名，定名票后开不阻塞。
- `tabs_vm.rs` 死读消费方接线（"语义保真留待接线"既定挂账）——独立票。
