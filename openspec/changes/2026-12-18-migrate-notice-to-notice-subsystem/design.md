# Design

## Context

change `add-notice-module` 已交付 `notice-subsystem`（contract/vm/client/view 四块）
并完成 bin 装配（`Domains.notice`、`notice_view`、`notice_wake` 前台泵、render 挂载），
但明写「v1 零生产点」。同期 change `retire-notice-merge-dialog` 把失败反馈并入了
dialog 的 `DialogSpec::Notice` —— 于是 49 个瞬态反馈生产点全部压在 dialog 上，
notice 域空转。

约束（既有，不因本 change 变化）：

- dialog = **单槽串行**（同时至多一框、居中模态 0.45 黑底、有回执对账词汇）；
  notice = **双通道并列**（info/warning 4 槽 + error 2 槽、右下角、发起即忘）。
- `notice` spec 7 条需求已完整覆盖迁移后的行为，本 change 不改 notice 能力。
- VM 禁 IO、服务侧零面板触碰；效果一律走共享效果队列 + GUI 前台泵。
- 业务键零入跨边界词汇 crate（dialog contract D10 同款纪律）。

分派判据与 49 点清单见 `proposal.md`；行为契约见 `specs/dialog` 与
`specs/agent-handoff` delta。

## Goals / Non-Goals

**Goals:**

- 37 个生产点改道 notice，12 个保留 dialog；dialog 的通知框只剩错误级一型。
- 分发口一分为二，`form_fail` 路由语义原样保留（按 `action_id` 不按文案）。
- 级别在迁移时一次判对 —— 尤其纠正"成功也标 Error"。
- 45 处测试读口调用点零改写。

**Non-Goals:**

- 不改 `notice-subsystem` crate 的词汇、VM 队列语义与 view 渲染。
- 不接 `NoticeClient`（反馈口 v1 仍是预留通路，见 D5）。
- 不改各域 `VmEffect::Notice` / `CppEffect::Notice` 等**既有变体**的语义与
  断言（只新增变体供级别判别，见 D4.1）—— agent / lua / cpp / missive 及
  bin 直调点级别单一，发出端完全不动。
- 不做声音提醒、不做"点击→焦点导航"等反馈消费。
- 不重判保留的 12 条（B1/B2 级别、形态按用户拍板原样留 dialog）。

## Decisions

### D1 · 分派判据：错误发生时 view 上有无"用户刚发起、还在等结果"的交互

- **无**（应用自动跑 / 自愈重试 / 异步回执落地时用户已走开）→ notice；
- **有**（点/提交/改配置，失败就发生在这条链路上，且是同步当场失败或业务门拒绝）
  → dialog。

**替代方案**：按"同步 vs 异步"切 —— 被否，`CtrlOutcome::Err` 与
`GitOpFinished` 都是用户点过按钮后的异步回执，按同步切会把它们留在 dialog，
与"瞬态反馈不该遮挡"的目标相反。按"是否用户主动发起"切 —— 被否，49 条里
46 条都有用户动作，切完等于没切。

**落地分派**：

| 去处 | 数量 | 位置 |
|---|---|---|
| dialog | 12 | `src/app.rs` 的 B1 同步投递即败 10 + B2 gate 拒绝 2 |
| notice | 37 | 后台 8 + B3 4 + B4 1 + B5 4 + B6 8 + B7 12 |

### D2 · 分发口拆二，`form_fail` 路由随 workspace 泵搬家

```text
现状  Domains::notify_dialog(action, text)
        ├─ 路由: sol_config_inflight && action==ACTION_CREATE → workspace.form_fail
        └─ tell_notice → dialog (MessageLevel::Error, 8s, 空 ReplyPort)

改后  Domains::notify_dialog(text)          → dialog    (12 处 bin 直调)
      Domains::notify_notice(action, text)  → notice    (5 个泵/分发上游)
              ├─ 路由 form_fail 原样搬入   ← 必须搬
              └─ tell_notice → notice (NoticeSpec, 空 NoticePort)
```

- **必须搬的理由**：带 `action` 的生产调用只有 `src/app.rs:1112`（workspace 泵）
  一处，而它正是要迁走的那条；留下的 12 处**全传 `None`**，路由分支对它们是
  永久 no-op。不搬 = 表单在途时的 create 失败丢行内错误。
- **`action` 参数从 `notify_dialog` 删除** —— 恒 `None` 的参数是死参数。
- `app.rs:1253` 已手工双写 `form_fail` + `notify_dialog(None, …)`，迁移后不受影响。

**替代方案**：保留单一 `notify_dialog(action, text)` 内部按级别分流 —— 被否，
分流依据是"发起点类别"而非级别，塞进一个入口会让 12 处调用永远背着一个
用不上的 `action`。

### D3 · `DialogSpec::Notice` → `NoticeError`，级别退出 dialog 词汇

```rust
pub enum DialogSpec {
    Confirm { title, message, default },
    Input   { title, message, prefill },
    Select  { title, message, options },
    NoticeError { title, message },   // 级别由变体名承担
}
// 删除: MessageLevel、level() 读口、lib.rs 对应 re-export
// 保留: NOTICE_TIMEOUT（B1/B2 用）、needs_feedback()、default_answer()
```

- view 侧 `frame.spec.level()` 配色分支删除 → 错误通知框恒 `theme.danger`；
  渲染分支改名 `NoticeError`。
- **替代方案 (a)**：保留三态 `MessageLevel`、生产只发 Error —— 被否，`Warning`
  将继续零使用，`level()` 失去全部生产调用方，同一词汇与 `NoticeLevel` 两处
  同构定义。只剩一态的枚举不是词汇，是包袱。
- **替代方案 (c)**：`Notice { title, message }` 隐含级别 —— 被否，变体名看不出
  级别，读 `match` 分支的人要靠注释才知道这是红卡；`NoticeError` 让级别在类型
  上自解释，将来真需要 `NoticeWarning` 是加变体而非加字段。

### D4 · 级别重判（只动迁过去的 37 条）

| 生产点 | 现状 | 改为 | 理由 |
|---|---|---|---|
| `workspace/vm:867` `GitOpFinished` `ok=true` | Error + 标题"操作失败" | **Info** | 成功完成事件（spec 要求发），现被硬标成红卡 |
| `workspace/vm:867` `ok=false` | Error | Error | 真失败 |
| `asset/vm:263` 注册失败 | Error | **Warning** | 50ms 自愈重试仍在跑，非终局 |
| `missible/vm:344 / :406` | Info | Info | 不动 |
| 其余约 30 条 | Error | Error | 真故障（不可达 / 超时 / 缺位 / 投递即败） |

`notify_notice` 不再硬编码级别 —— 级别由**发起点**给。

#### D4.1 · 级别必须随效果走：两个域各加一个效果变体

`*Effect::Notice` 是各域的唯一通知出口且**不携带级别**，消费端（`src/app.rs`
泵）拿到手无从判断谁是谁。文案前缀判级（`"完成:"` vs `"失败:"`）违反既有
纪律「路由按 id 不按文案」，故在**效果变体**上表达"发生了什么"，由 bin 泵
**唯一**映射到 `NoticeLevel`：

```rust
// crates/workspace-subsystem/src/vm/mod.rs
pub enum VmEffect {
    Notice(Option<String>, String),     // 失败 → Error（现有变体，失败断言零改写）
    Completed(Option<String>, String),  // 成功完成 → Info（新增）
    …
}
// crates/asset-subsystem/src/vm/mod.rs（现仅 Notice 一个变体）
pub enum VmEffect {
    Notice(String),    // 刷新/动作失败 → Error（现有变体）
    Retrying(String),  // 注册自愈重试中 → Warning（新增）
    …
}
```

- 变体名表达**发生了什么**，不是级别词 —— `NoticeLevel` 仍只在
  notice-subsystem 一份，不制造同构重复（与 D3 删 dialog `MessageLevel`
  同一条理由）。
- 失败走原变体 → **现有失败断言零改写**；新增面只有两处生产分支、bin 泵
  两个 match 臂、以及新增的级别断言。
- **替代方案**：各域依赖 `notice-subsystem` 直接携带 `NoticeLevel` —— 被否，
  为传一个枚举给 4 个域各加一条依赖边；且"效果描述发生了什么、级别是呈现
  策略"的分层更干净，将来新增域不必先选边。

### D5 · 用空口直投，不接 `NoticeClient`

`NoticeClient::new(vm, me, wrap)` 要求每个发起方铸自己的消息类型。但现有 21 个
经漏斗的发起点**全部是"铸空口直投"**（`tell_notice` 里 `Arc::new(|_| {})`），
反馈 v1 也是 no-op。故迁移形态 = `tell_notice` 原样换域：

```rust
fn tell_notice(notice: &NoticeDomain, level: NoticeLevel, text: String) {
    log::info!("[notice] {text}");
    let show = Show { id: NoticeId::next(),
                      spec: NoticeSpec::with_timeout(level, text, …),
                      reply: Arc::new(|_| {}) };   // 空口，同现状
    if notice.vm().tell(show).try_send().is_err() { log::warn!(…) }
}
```

- **零改动任何发起方的 mailbox / 消息类型** —— 迁移面收敛在转发口。
- `NoticeClient` 留给将来真正要消费反馈的点（`Docs/pending-decisions.md` 的
  "点击→焦点导航"挂账）。
- `HostAnswerPort`（`src/vm/answer.rs`）持 `NoticeDomain`（`Clone + Send`，与它
  现持 `DialogDomain` 同形），后台流水线直投不变。

**替代方案**：给 `Domains` 建一个统一 `NoticeClient` —— 被否，`new` 需要
`ActorRef<A>` + `fn(NoticeFeedback) -> M`，而 `Domains` 不是 actor，硬造消息类型
只为满足一个 v1 不消费的口。

### D6 · `test_kit` 五个读口改双域窥视，45 个调用点零改写

迁移后失败反馈分居两个效果队列，但 `queued_notice / notice_texts / notice_text /
wait_notice / dismiss_notices` 的**签名与语义不变**（"最新一条失败反馈"）：

- `notice_texts`：先取 `dialog.peek_effects()` 的 `!needs_feedback()` 条目，
  再取 `notice.peek_effects()` 的 `Effect::Show` 条目，屏上相位各自读
  `DialogView::frame()` 与 `NoticeView::rows()`，按产生时序合并、末条 = 最新。
- `wait_notice`：每拍同时 `advance_clock` 两条 wake 泵（`DIALOG_WAKE_INTERVAL_MS`
  与 `NOTICE_WAKE_INTERVAL_MS` 取大者）。
- `dismiss_notices`：两边都清 —— dialog 走 `cancel(id)`，notice 走超时推进 /
  `NoticeView` 出槽。

**替代方案**：按去处把 45 处调用拆成 `wait_dialog_notice` / `wait_notice` —— 被否，
45 处调用点大多**不关心**反馈落在哪个域，拆开是纯噪声。

### D7 · missive 撤掉提示条的簿记，只留单选框的

`show_forward_dialog` 现经 `DialogClient::show(DlgKey::Forward(id), spec, timeout)`
—— 提示条也吃同键撤旧。迁移后：

- **提示条** → `tell_notice(notice, level, text)`，无 `DlgKey`、无簿记、无撤旧
  （notice 本就发起即忘；spec delta 已钉"先前提示条不被后续激活撤走"）；
- **单选框** → `DialogClient::show(DlgKey::Forward(id), Select, timeout)` 原样不动
  （对账与同键撤旧仍需要）。

`show_forward_dialog` 拆成 `show_forward_notice(level, text)` 与
`show_forward_select(id, spec)` 两个出口。

### D8 · 断言口径随迁

- 凡断言"失败反馈上屏"的用例：`dialog.take_effects()` 的 `Effect::Open{Notice}`
  → `notice.take_effects()` 的 `Effect::Show`；`!spec.needs_feedback()` 判据 →
  按域判（dialog 侧仍用 `needs_feedback`，notice 侧认 `Effect::Show`）。
- `notify_dialog_routes_form_failure_and_tells_dialog` 拆/改写为
  `notify_notice_routes_form_failure_and_tells_notice`，路由两分支断言不变，
  尾巴从 dialog 效果队列改 notice 效果队列。
- `src/view/dialog/overlay_tests.rs` 的 `notice_spec()` helper 与通知框渲染用例
  改用 `NoticeError`；`missives_tests.rs:743` 的 Info 断言改查 notice 域。
- dialog crate 内 contract/vm/view/shared 四组测试的 `notice()` fixture 随变体
  改名；`MessageLevel` 相关断言删除。

## Risks / Trade-offs

- **[error 通道仅 2 槽，约 30 条 Error 迁入]** 连续失败会排队、后到的等空位。
  → 缓解：这是 `notice` spec 的设计意图（上屏才起钟、排队不计时）；`[notice]`
  日志镜像保留，排队期间文案仍可从 debug 控制台/日志复现。
- **[B2 gate 拒绝留居中模态卡]** "下有 agent 会话"这类业务拒绝较常发生，
  每次都要手动点"关闭"，连续操作多仓时反复打断。 → 缓解：按用户拍板保留；
  若日后嫌烦，单独把它降级到 notice 是一行改动（已在 Non-Goals 外）。
- **[`app.rs:1253` 双呈现]** 添加 solution 投递即败会同时落 `form_fail` 行内
  错误与居中红卡。 → 缓解：现状即如此，本 change 不放大；行内错误是表单的
  就地反馈，红卡是点名操作，两者语义不同。
- **[成功通知改 Info 后行为可见变化]** 用户会第一次在右下角看到"拉取完成"
  提示条（原先弹的是红色"操作失败"卡）。 → 缓解：这正是 spec 要求的 completion
  notice，改动是纠错；测试补一条成功分支断言钉住级别。
- **[测试相位跨两域]** `wait_notice` 要同时推进两条 wake 泵，漏推任一条会让
  断言超时。 → 缓解：读口内部统一推进，调用方无感；`NOTICE_WAKE_INTERVAL_MS`
  与 `DIALOG_WAKE_INTERVAL_MS` 在读口内取大者一次推够。
- **[漏斗拆分触碰 17 个调用位]** `notify_dialog` 改签名会波及全部调用点。
  → 缓解：12 处留下的只删一个恒 `None` 的参数（机械改写）；5 处迁走的改调
  `notify_notice`；两组可分提交、分组跑测。

## Migration Plan

1. **词汇先行**：`DialogSpec::NoticeError` 改名 + 删 `MessageLevel`/`level()`，
   全仓编译器驱动改写 —— 此时 49 个生产点仍全在 dialog，行为零变化。
2. **开新口**：`Domains::notify_notice` + `tell_notice` 换域版本并存，
   `form_fail` 路由复制过去（暂不接线），跑绿基线。
3. **分组改道**（每组独立提交、独立跑测）：
   a) 5 个效果泵/分发上游 → `notify_notice`；
   b) `src/vm/answer.rs` 死会话通知直投 notice；
   c) missive 4 处拆口改道；
   d) 级别重判（D4）随 a) 一并落。
4. **收口**：删 `tell_notice` 的 dialog 版本、`notify_dialog` 删 `action` 参数；
   `test_kit` 双域窥视（D6）在 a) 之前先落，避免中间态断言红。
5. **回滚**：按提交粒度 revert 即可 —— 步骤 1 是纯改名，步骤 3 每组都是
   单向改道，无数据迁移、无状态残留。

## Open Questions

无 —— 分派、级别、变体形态、路由、测试口径均已在探索期拍板；
`NoticeClient` 的接入时机（反馈真正被消费时）留待后续挂账项，不改本设计。
