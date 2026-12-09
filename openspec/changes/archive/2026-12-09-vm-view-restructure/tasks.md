# Tasks

## 1. 目录骨架搬家（纯移动 + 路径修复，行为零改）

- [x] 1.1 建 `src/vm/`、`src/view/` 骨架；`shell/` `center/` `debug/` `settings/`
      `log_viewer/` `solution_config/` `menu.rs` `console_surface.rs` 整体移入
      `view/`，main.rs/app.rs 的 `mod`/`use` 路径机械修复；验证：`cargo check`
      与 `cargo test` 全绿，`git diff --stat` 除路径外零语义改动
- [x] 1.2 `service_layer.rs` 主体移入 `vm/mod.rs`（struct 名暂不改）、
      `domain_handles.rs` → `vm/handles.rs`、`tabs_vm.rs` → `vm/tabs.rs`、
      `service_registry.rs` → `vm/registry.rs`、`actor_runtime.rs` →
      `vm/runtime.rs`；测试面路径同改；验证：`cargo test` 全绿
- [x] 1.3 四区落位对账：`grep -rn "mod " src/main.rs` 清单与 design D1 目标树
      一致（vm/view/host/launcher 四区 + app.rs 留根）；验证：对账清单贴入提交
      信息，无区外孤儿模块

## 2. BusHealth 拆分 + theme_preference 拆半

- [x] 2.1 `bus_health.rs` 拆 `vm/notice.rs`（`NoticeVM { queue, notice }`）
      与 `vm/metrics.rs`（`MetricsVM { threads, dropped_frames, sessions,
      actor_counts, env_sampled, states }`，`ActorDomainCounts` 随迁；
      `states` 头注注明"待服务状态页消费"——design D6）；既有脏门/notice 测试
      随迁改类型名；验证：原断言逐条等价通过（`cargo test notice metrics`）
- [x] 2.2 装配 struct 两态助手改道：`with_bus_health_mut` 拆 `with_notice_mut`
      /`with_metrics_mut`，`bus_health_of` 同拆；`take_notices`/`sample_*`
      语义与签名形状逐字保真（design D5/D7 纪律）；app.rs、shell 读口
      （`bus_health_notice` → `vm/notice.rs` 读口）、debug threads_pipeline
      采样口机械改道；验证：`cargo test` 全绿，红条链路测试
      （solution_config/panel_tests 写失败 notice 断言）原样通过
- [x] 2.3 `theme_preference.rs` 拆半：`ThemePreference`/`ThemePrefVM` →
      `vm/theme_pref.rs`；`load_at`/`save_at`（及磁盘镜像 IO）→ `host/`
      （design D7）；`resolve`/`apply` gpui 半边随 IO 侧；验证：`cargo test
      theme` 全绿（含 menu_tests 的主题钉），host 区头注住户清单更新

## 3. `ServiceLayer` → `Domains` 改名

- [x] 3.1 引入 `pub type ServiceLayer = Domains;` 过渡别名，struct/impl 改名
      `Domains`；验证：`cargo test` 全绿（零调用点破坏，design 风险条过渡法）
- [x] 3.2 全仓调用点（app.rs 217 处 + 测试面 + 注释）机械替换为 `Domains`/
      `domains` 路径，出清过渡别名；验证：`grep -rn "ServiceLayer\|service_layer"
      src crates` 零残留（历史归档不计），`cargo test` 全绿
- [x] 3.3 `Docs/glossary.md` 命名纪律 `-layer` 条目改注"已随
      vm-view-restructure 出清"（历史行不删）；验证：glossary 待定表与命名
      纪律措辞复核一致

## 4. 退役陈列消解 + 收口

- [x] 4.1 `domain_shells.rs` 测试并入 `vm/` 测试面（钉法叙事注释随迁），
      模块删除；验证：迁移后的 `unrelated_domain_flip_does_not_wake_a_domain`
      等价通过
- [x] 4.2 全票收口对账：`grep -rn "bus_health\|BusHealth\|domain_shells\|\
      domain_handles\|tabs_vm\|actor_runtime\|service_registry" src crates`
      零旧路径残留（归档注释里的历史指称除外）；`cargo test` 全量绿；
      `openspec validate` 绿；对账结果贴入提交信息

## Workflow follow-up

- 评审满足后 `/opsx-archive` 归档本 change。
