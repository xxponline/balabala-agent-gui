# Tasks

## 1. file-service crate（读路五动词，零 GUI 依赖）

- [x] 1.1 crate 脚手架 + `contract` 消息词汇：`Open` 三态回执 `Ready{content,handle}|Pending{handle}|Failed{reason}`、`Progress`、`Cancel`、`Watch/Unwatch`、`FileChanged`（不带内容）。验证：`cargo build -p file-service` 零警告，typed 消息全编译。
- [x] 1.2 `local-file` work thread 读文件 + 有效性校验（存在/权限/非文本并入 Open 回执）。验证：单元测试——小文本 Ready；缺失/权限/非文本各出 `Failed{reason}`。
- [x] 1.3 `service` actor：状态表 `{path→Reading/Watching}`、Open 分派（快读直返 / 慢读 Pending + 定时 Progress）、`Cancel(handle)` 取消在途、未知/已完 handle 取消幂等无害。验证：kameo 测试——慢读取消后无完成投递；已完 handle 取消无事。
- [x] 1.4 Watch/Unwatch：读完自动挂监听、变更通知带 path 不带内容；`Unwatch` 停通知 + 取消该文件在途读；未监听文件 unwatch 幂等。验证：测试——外部改文件收到 `FileChanged`（无内容载荷）；unwatch 后静默；unwatch 取消在途读。
- [x] 1.5 数据主权条款自证：交付后服务无内容回读口，长期状态只有读/听。验证：测试断言无任何 API 可取回已交付内容；模块文档写明条款。

## 2. detail-content VM（entry 状态机 + 门卫）

- [x] 2.1 crate 脚手架 + `DetailContentVM` kameo actor（asset 模板：`ActorRef<FileService>` 注入、`Shared` 推口、版本化快照 `map<path,Entry>`、内容 `Arc<str>`）。验证：`cargo build -p detail-content` 零警告；快照版本递增测试。
- [x] 2.2 entry 状态机 + 先开签：受理即调 Tabs 开签口（不等内容），`Loading{handle,pct}→Ready/Failed`；Loading 在途重复 intent 不二次读。验证：测试——受理即开签；重复 intent 去重。
- [x] 2.3 认领门 + 分派纯函数：`.rs/.lua/.md` 认领、`md→MdView`、`rs/lua→PureTextView`、其余 no-op（无任何可见变化）。验证：测试对齐 spec 场景（Unclaimed / rs / lua / md 分派）。
- [x] 2.4 重载与 Dirty/Failed 语义：`FileChanged` 置 Dirty 幂等；reload 复用状态机（Dirty→Loading→Ready/Failed）；失败显 reason。验证：测试——多次变更幂等一格；reload 成功清 Dirty；reload 失败显错。
- [x] 2.5 `VmUnwatch`：撤内容 + 停监听 + 取消在途读；重开全新读/全新监听。验证：测试——关签后 `FileChanged` 不再达且内容已丢；reopen 走全新链。

## 3. view 搬迁（`detail-content/src/view`，IO 出 view）

- [x] 3.1 `text::PureTextView` 搬迁改名（原 `EditorPanel`）：构造期读盘拆除，改绑 `DetailDomain`；渲染 Loading/Failed 态；只读双保险保留。验证：view 测试——渲染 domain 内容、输入不改内容、无保存口。
- [x] 3.2 `md::MdView` 搬迁（原 `MdPanel`）：双态构造保留、切换钮（就地切换/模式不持久/文本签无钮）、Loading/Failed。验证：测试期望值按原 md 场景保留（渲染默认、就地切换、重开回 Rendered）。
- [x] 3.3 `common` 顶栏 chrome：仅 [重载]、Dirty 常驻、无忽略、不自动重载、多次变更不叠。验证：测试——Dirty 显示 chrome；点 [重载] 发 reload 命令；连续变更恒一格。
- [x] 3.4 死件随迁清理：两面板 `app`/`panel_id` 死字段、空 `on_removed` 注释链随搬迁处置（trait 默认即可）。验证：build 零警告（无 `allow(dead_code)` 需要）。

## 4. 壳接线（接口注入 + 账本回边）

- [x] 4.1 `DomainHandles` 增 `detail` 句柄；Tabs 开签口接口定义于 detail-content、实现在 `src/shell`（组 TabKey → `TabsVM::open_tab`）。验证：测试——VM 经开签口落账本开签。
- [x] 4.2 AssetVM 打开注入口（接口）：资产树点击 → 注入口 → Tell DetailContentVM（仅 path，AssetVM 不经手数据）。验证：测试——点击 md 行触发 Tell；资产域零内容载荷。
- [x] 4.3 registry 反向委托：`claims_file`/`build_file` 委托 detail-content 认领/分派，registry 留壳策略。验证：registry 测试改口径后等幂语义保留（rs/lua/md 认领、其余不认领）。
- [x] 4.4 `note_layout`/`reconcile` 转发 `VmUnwatch`（File 族键，账本单一回边）。验证：测试——用户关签 → VM 撤内容/停监听（spec 场景 "Close stops the watch"）；拖拽换位不误触发。

## 5. 入口换轨 + 测试迁移（验收口径：决议清单外零变化）

- [x] 5.1 旧文件臂下线：`app.open_object` 的 claim/读盘旧链路收缩退役（非文件族入口不动）。验证：旧链路注释/死代码 grep 清零。
- [x] 5.2 `tab_tests` 驱动缝重写：open 驱动换 Tell 链（保留 downcast 等测试读口语义），期望值逐条对账 proposal 附录决议 #1-#8——对不上的改写 = 事故停下报。验证：对照清单随 tasks 留档，测试全过。
- [x] 5.3 spec 场景覆盖补全：进度/取消/监听/unwatch/Dirty/Failed/分派各场景有测试映射（两份新 spec 逐场景核对）。验证：场景→测试映射表随 tasks 留档，无空挂场景。

### 5.3 场景→测试映射表（两份新 spec + center-tabs delta 逐场景核对）

**detail-content（9 需求）**
1. 内容主权: 域持内容/零读盘 → `text_viewer_renders_domain_content_readonly`（view+tab_tests）; 关签即丢 → `close_drops_content_and_stops_watch`（vm）+ `closed_tab_can_be_reopened`（关签撤 entry 断言）
2. 认领分派: 未认领零变化 → `unclaimed_object_opens_nothing`（vm）+ `open_object_without_handler_is_noop`/`rs_file_opens_viewer_non_rs_noop`（tab_tests）; rs/lua→text → `lua_viewer_shows_content_readonly`; md→MdView → `md_opens_rendered_with_dual_states`
3. 先开签: 慢读进度 → `slow_read_replies_pending_then_completes`（file-service）+ `settle_drives_state_machine`（vm Loading 态）+ `loading_and_failed_render_pages`（view Loading 页）; 重复不二读 → `duplicate_open_starts_no_second_read`（vm）+ `open_object_twice_yields_one_tab`（tab_tests）
4. 失败可见: 点名原因 → `reload_failure_shows_reason`（vm）+ `text_viewer_shows_error_page_on_failed_reload`（view）+ `missing_file_replies_failed`（file-service）
5. 变更 chrome: 亮条/无自动重载/恒一格 → `dirty_chrome_lights_then_reload_clears`（view）+ `file_changed_marks_dirty_idempotently`（vm 幂等）
6. 重载: 换新内容 → `reload_replaces_content_with_fresh_read`（vm）+ chrome 测试重载段（view）; 失败显错 → `reload_failure_shows_reason`
7. 关签停听: → `close_drops_content_and_stops_watch`（vm）+ `unwatch_stops_notifications`（file-service）+ tab_tests 关签撤 entry; 重开新监听 → vm close 测试 reopen 段 + `closed_tab_can_be_reopened`
8. md 切换: 就地/重开复位/文本签无钮 → `md_viewer_renders_and_toggles_in_place`、`md_new_panel_starts_rendered`（view）+ `md_toggle_action_dispatches_in_place`、`md_dedup_close_reopen_resets_to_rendered`、`md_toggle_absent_on_console_and_rs`（tab_tests）
9. 只读: 键入不改 → tab_tests 三处 input 断言（rs/lua/md source）+ view 测试 input 段

**file-service（5 需求）**
1. 三态回执: 快读 Ready → `small_file_replies_ready` + `small_text_reads_ok`; 慢读 Pending+进度 → `slow_read_replies_pending_then_completes`; 校验失败点名 → `missing_file_replies_failed` + local_file 五条原因测试
2. 取消: 在途抑制 → `cancel_aborts_inflight_read`; 已完/未知幂等 → `cancel_of_finished_handle_is_harmless`、`cancel_unknown_handle_is_noop`
3. 读完挂听: 变更必达 → `successful_read_installs_watch_and_notifies`; 只带 path → 同测试载荷 dump 断言 + `FileChanged{path}` 类型面
4. 停听: → `unwatch_stops_notifications`; 取消在途 → `unwatch_cancels_inflight_read`、`unwatch_unknown_file_is_noop`
5. 不持内容: → `delivered_content_is_not_retained`

**center-tabs delta**: `.rs` 开 viewer → `rs_file_opens_viewer_non_rs_noop`; Unclaimed → noop ×2（入口层语义保留, 认领谓词随迁 detail-content）; 非文件族同入口 → 既有 console/section/config 测试不变; 位次不在模型 → 既有布局测试不变

## 6. 收口验收门

- [x] 6.1 `cargo test --workspace` 561+ 通过 / 0 失败 ×2（基线只增不减）。
- [x] 6.2 `cargo build` 零警告 + `cargo clippy --locked` exit 0 且 warning ≤ 基线。
- [x] 6.3 grep 门：`EditorPanel`/`MdPanel`/旧读盘链路/`on_removed` 摘表注释全仓清零（specs/archive 除外）。
- [x] 6.4 `openspec validate --all` exit 0。

## Workflow follow-up

- 提交（中文 commit，按组列明）并推送 `origin/master`。
- 归档至 `openspec/changes/archive/`（sync spec delta 后 `mv`）。
