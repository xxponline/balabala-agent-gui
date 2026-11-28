# Tasks

## 1. 配置文件约定 (design D2)

- [x] 1.1 `src/settings/`（或 `src/project_model` 邻位）新增 service config 帮助模块：`path(workspace_dir, service_id)` → `.balabala.<service>.json`，`load<T>`（缺失/坏 JSON/版本不符 → `None`）与 `save<T>`（带 `"version": 1`）—— 验证：单元测试覆盖 缺失/损坏/版本未知/正常读写 四路
- [x] 1.2 帮助模块文档注释写明 "唯一写者是服务本身 + service id 即文件名（改 id = 搁浅旧文件）" 纪律 —— 验证：`cargo doc` 无警告、注释在位

## 2. 面板注册表 (design D3)

- [x] 2.1 主 crate 新增 release 级注册表模块（`register`/`sections`/按 id 去重替换），工厂签名对齐 debug section 工厂 —— 验证：单元测试 注册→列表→重复 id 替换
- [x] 2.2 注册表接入装配链（`TerminalApp::new` 侧 register 点，与 debug `register_builtin` 并列）—— 验证：装配测试断言注册表在装配后含测试面板

## 3. View > Settings… 入口 (design D4)

- [x] 3.1 View 菜单加 `Settings…` 子菜单：按注册序列面板标题；空注册表 → 项在但选择无动作 —— 验证：菜单构建测试 断言 子菜单标题顺序 / 空表惰性
- [x] 3.2 选择面板 → 走既有中槽开签路径（console 后追加、去重、已开聚焦）—— 验证：测试开两次同一面板得到单签且聚焦
- [x] 3.3 与并行 change `add-theme-preference` 的 View 菜单 delta 对账（合并顺序无关，条目不重叠）—— 验证：`cargo test` 全绿含 menu_tests

## 4. 写路径纪律验证 (design D5/D6)

- [x] 4.1 测试面板经 ask 路径改配置的端到端测试：面板发 ask → 测试服务回 `OpResult` → `Err` 时 notice 点名操作 —— 验证：测试断言 回执配对 + notice 文案 + 服务侧落盘单点（面板无写路径）
- [x] 4.2 集成核对：`cargo test` 全绿 + `openspec validate --strict` 通过

## Workflow follow-up

- 归档：`openspec archive service-config`（specs 合入主 spec）
- 后续 change `cpp-language-service` 以首个真实注册者接入本机制
