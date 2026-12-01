# Tasks

## 1. 契约与服务端 (crates/solution-service)

- [x] 1.1 `CreateReq` 增加 `register_to_asset_manager: Option<bool>` 与
      `git_enabled: Option<bool>` 字段（design D1），修复全部编译报错的
      构造点（service.rs 测试、src/app.rs、src/service_layer.rs 各处按需
      传 `Some(...)` 或 `None`）；验证：`cargo check --workspace` 通过
- [x] 1.2 `on_create` 用 `unwrap_or(true)` 取请求值替换硬编码
      `true/true`，并补服务端测试：创建时带 `register=false` 落盘为
      `false`、`None` 落盘为 `true`；验证：`cargo test -p solution-service
      create` 相关测试通过
- [x] 1.3 补交树行为测试：带 `register=false` 创建的 solution 其 project
      不出现在 `handoff()`（复用既有 4.3 门控测试的断言形状）；验证：
      该测试通过且既有幂等测试（`create_dedup_matrix` 等）不回归

## 2. 视图提交缝 (src/app.rs)

- [x] 2.1 `request_create_solution` 增加两个 flag 参数并透传进
      `SolCreateReq`，更新 app.rs 内全部调用点（含测试）；验证：
      `cargo check` 通过
- [x] 2.2 补提交缝测试：经表单缝创建时传 `register=false`，树快照中该
      solution 的 item 值为 `false`；验证：该测试通过

## 3. 表单 UI (src/solution_config)

- [x] 3.1 `SolutionConfigPanel` 增加两个默认勾选的本地状态字段
      （design D4），render 两个勾选框，文案「注册到资产树」/「git 管理」
      （design D3，与右键菜单同词），并挂 test 观测锚点；验证：
      `cargo test solution_config` 渲染测试通过
- [x] 3.2 `submit()` 把勾选值经 app 缝带到 `CreateReq`；补 panel 测试：
      默认勾选提交 → 两 flag 为 `Some(true)`；取消勾选注册 →
      `Some(false)`；验证：`cargo test solution_config` 全部通过
- [x] 3.3 补规格场景对应的端到端测试：取消注册勾选创建后，solution 行
      与 project 行出现在左槽、asset 注册不发生（spec delta 场景
      "Unchecking registration keeps the project out of the asset tree"）；
      验证：该测试通过

## 4. 集成验证

- [x] 4.1 全量 `cargo test` 通过，无既有测试回归（重点：app.rs 既有
      create/幂等测试、panel_tests、solution-service 测试）
- [x] 4.2 `openspec validate solution-create-flags --strict` 通过
