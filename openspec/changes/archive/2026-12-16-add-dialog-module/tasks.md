# Tasks

## 1. 基础设施：dialog-service crate 骨架

- [x] 1.1 新建 `crates/dialog-service/`（Cargo.toml + src/lib.rs 模块级文档，依赖 kameo/tokio/log 与既有域同源），根 Cargo.toml 注册 workspace 成员；验证：`cargo check -p dialog-service` 通过
- [x] 1.2 `contract.rs`：`DialogSpec(Confirm|Input|Notice)` / `Answer(Confirm|Input)` / `Feedback{id, answer}` / `DialogId` / `Show` / `Cancel` / `Effect(Open|Close)` + 进程级 `AtomicU64` id 分配（design D8/D10），模块文档写明"业务键与执行逻辑不进本 crate"；验证：单元测试断言 id 跨 client 共享计数唯一、类型形状符合 spec「跨边界词汇最小集」

## 2. DialogVM actor（排队 / 超时 / 裁决）

- [x] 2.1 `shared.rs`：`Shared { effects: Mutex<Vec<Effect>> }` + `take_effects`（asset `take_effects` 同款），验证：单元测试断言入队/取件/取空
- [x] 2.2 `service.rs`：Show 受理入队、队首才开框、开框时 arm 超时（`spawn(sleep → self.tell(Timeout{id})`，design D3/D4）并落 Open 效果；验证：测试断言「排队期间不计时」（队首未开框前投超时消息不产生回执）与「第二个弹框排队」
- [x] 2.3 赢家裁决：人答（GUI tell Answer）与超时消息先到先得，赢家 = pending 查表命中 → Close 效果 + 回执投递 + 移除 pending，输家查表落空静默丢弃；验证：测试断言超时/人工竞争只产生一次回执、迟到者零动作（spec「超时与人工竞争」）
- [x] 2.4 Cancel 撤旧、通知框 dismiss 即出队（无回执无超时）、回执投递失败（发起方停/信箱满）丢弃+日志不阻塞队列；验证：三项各一条测试（spec「同键覆盖撤旧」「关闭通知即出队」「回执投递失败不阻塞队列」）
- [x] 2.5 `spawn_service` 直起面：`mailbox::bounded` + `PreparedActor` + 裸 `handle.spawn`，crash → log + `on_crash` 只上报不拉起（agent-service 范本）；验证：测试断言 panic 落 crash 回调、正常停止零动作

## 3. 使用方脚手架 client.rs

- [x] 3.1 `DialogClient<K>`：`new(vm, me, wrap)` 构造回执口（`Arc<dyn Fn(Feedback) + Send + Sync>`，design D2）、`show`（分配 id、同键撤旧、try_send 失败静默留日志）、`received` 对账（命中返回 `(K, Answer)` / 落空返回 None）、`cancel`；验证：单元测试覆盖四个面——成功发起、DialogVM 不可达静默失败、陈旧回执返回空、同键覆盖后旧回执对账为空（spec「发起方经脚手架发起弹框」「回执经业务键对账」「同键覆盖撤旧」）

## 4. 装配与首个使用方

- [x] 4.1 `src/vm/mod.rs`：Domains 装配第 7 个 `spawn_service`（同既有六域纪律，crash 挂 `on_crash_hook` 注册表）；验证：`cargo check` 通过 + 既有 `vm` 测试全绿
- [x] 4.2 `crates/agent-service`：`contract.rs` 增 `AgentMsg::DialogFb(Feedback)`（+ 发起入口 `BeginCloseConfirm`），`service.rs` 增 `DlgKey` + `DialogClient` 字段 + `begin_close_confirm`（Confirm 框、default = `false`、timeout 30s）/ `on_dialog_fb`（对账 → `core_close`）用法落点；验证：agent-service 测试断言发起一行 + 回执臂对账执行（design 使用示例的行为）
  - **口径变更（操作者拍板 C）**：原 `begin_rename`（Input 框、default=原名）改作 Confirm —— 改会话名会打断既有书信的复合身份路由（`composite_id(root, name)` spawn 时固化，`answer.rs`/`handoff.rs` 重建比较），身份稳定不在本 change 边界；overlay 的 `Input` 三型能力保留。

## 5. GUI 半边：overlay 与前台泵

- [x] 5.1 `src/view/dialog/`：`DialogView` overlay 三型组件（Confirm / Input / Notice，单槽渲染，同 `dialog_op` 纪律）；验证：`overlay_tests.rs` 断言三型渲染、输入注入、取消/确认按钮产出（无原生窗口，spec「测试中不依赖原生对话框」）
- [x] 5.2 `src/app.rs`：`dialog_wake` 前台泵（asset wake 同款按拍驱动）——取 Open 效果开 overlay、取 Close 效果关 overlay，服务侧零面板触碰；验证：测试 `advance_clock` 按拍驱动断言「取件开框」「赢家关框」（spec「overlay 经前台泵呈现」）
- [x] 5.3 overlay 答复通路：用户提交/取消 → `tell Answer{id, 值}` 回 DialogVM（取消 = default 值，design D6）；验证：端到端测试——发起 → 泵拍开框 → 注入答复 → 回执对账返回业务键与答复

## 6. 集成验证

- [x] 6.1 全链路测试：排队串行 + 超时兜底（开框起钟、default 回执与人工不可区分）+ 同键覆盖撤旧在测试中一次性走通；验证：测试通过且断言覆盖 spec 对应 scenario
- [x] 6.2 守卫回归：`cargo test` 全绿；`test-hermeticity` 的 grep 守卫不破（dialog 模块零 rfd/原生引用）；验证：命令执行结果
- [x] 6.3 `openspec validate --change add-dialog-module` 通过

## Workflow follow-up

- 实现完成、评审通过后 archive 本 change。
- Verify the archived result.
