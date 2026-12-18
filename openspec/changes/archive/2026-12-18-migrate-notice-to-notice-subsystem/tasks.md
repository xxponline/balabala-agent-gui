# Tasks

## 1. dialog 词汇改名（行为零变化）

- [x] 1.1 `crates/dialog-subsystem/src/contract.rs`：`DialogSpec::Notice{level,title,message}` → `NoticeError{title,message}`；删除 `MessageLevel` 枚举与 `level()` 读口及相关 doc；`lib.rs` 同步 re-export。验证：`cargo build -p dialog-subsystem` 绿，且 `rg 'MessageLevel|\.level\(\)' crates/dialog-subsystem` 零命中
- [x] 1.2 `crates/dialog-subsystem/src/view/mod.rs`：删除 `frame.spec.level()` 级别配色分支（错误通知框恒 `theme.danger`），渲染分支改名 `DialogSpec::NoticeError`。验证：`cargo test -p dialog-subsystem` 绿
- [x] 1.3 dialog crate 四组测试 fixture 随迁：contract `vocabulary_shape_matches_minimal_set` 改四型形状并删级别断言、vm `notice()` helper 改名、view 三个通知框用例、`vm/shared.rs` 队列 fixture。验证：`cargo test -p dialog-subsystem` 全绿
- [x] 1.4 全仓构造点编译驱动改写：`src/view/dialog/overlay_tests.rs::notice_spec`、`src/vm/mod.rs::tell_notice`、`src/vm/answer.rs`、`crates/missive-subsystem/src/vm/mod.rs` 四处构造点。验证：`cargo build --workspace` 绿 —— 此时 49 个生产点仍全走 dialog，行为零变化
- [x] 1.5 改名基线回归。验证：`cargo test --workspace` 绿

## 2. 开新口与读口先行（与旧口并存，不改道）

- [x] 2.1 `src/vm/mod.rs` 新增 `tell_notice(notice: &NoticeDomain, level: NoticeLevel, text: String)`（空 `NoticePort` 直投 + `[notice]` 日志镜像 + 不可达 `log::warn` 即弃，design D5）与 `Domains::notify_notice(action, text)`，`form_fail` 路由原样复制（design D2）。验证：新增单测 `notify_notice_routes_form_failure_and_tells_notice` 覆盖两分支 —— 路由命中走 `workspace.form_fail` 且出 `Effect::Show`，未命中仅出 `Effect::Show`
- [x] 2.2 `src/view/test_kit.rs` 五个读口改双域窥视（design D6）：`notice_texts` 合并 dialog `!needs_feedback()` 流与 notice `Effect::Show` 流及各自屏上相位；`wait_notice` 同拍推进 `DIALOG_WAKE_INTERVAL_MS` 与 `NOTICE_WAKE_INTERVAL_MS` 取大者；`dismiss_notices` dialog 走 `cancel(id)`、notice 走出槽，两边都清。验证：`cargo test --workspace` 绿，且此刻 notice 侧零生产点、读口输出与改前逐字等价（回归判据）
- [x] 2.3 并存基线：确认旧口未受影响。验证：`cargo test --workspace` 绿

## 3. 改道 · 效果泵与分发上游（5 处）+ 级别重判

- [x] 3.1 `crates/workspace-subsystem/src/vm/mod.rs` 新增 `VmEffect::Completed(Option<String>, String)`，`GitOpFinished` 按 `ok` 分流（成功 → `Completed`，失败仍 → `Notice`），design D4.1。验证：`cargo test -p workspace-subsystem` 绿，既有失败断言 `git_finished_badges_and_label` **零改写**，新增用例断言成功分支推 `Completed`
- [x] 3.2 `crates/asset-subsystem/src/vm/mod.rs` 新增 `VmEffect::Retrying(String)`，`register_failed` 改推它（刷新/动作失败仍推 `Notice`），design D4.1。验证：`cargo test -p asset-subsystem` 绿，既有 `刷新资产失败` 断言零改写，新增用例断言注册失败推 `Retrying`
- [x] 3.3 `src/app.rs` 四个泵改调 `notify_notice`（`:461` asset、`:567` lua、`:590` cpp、`:1112` workspace），并按变体映射级别：`Completed` → `Info`、`Retrying` → `Warning`、`Notice` → `Error`。验证：新增断言「git 操作成功 → notice `Effect::Show` 携带 `NoticeLevel::Info`」「注册失败 → `Warning`」；既有 asset/lua/cpp/workspace 失败用例改查 notice 效果队列后绿
- [x] 3.4 `src/vm/mod.rs::Domains::dispatch`（agent `VmEffect::Notice`）改调 `notify_notice`，级别 `Error`。验证：`failed_control_reply_shows_notice` 等 agent 失败用例改查 notice 效果队列后绿

## 4. 改道 · 直投与 missive

- [x] 4.1 `src/vm/answer.rs::HostAnswerPort` 改持 `notice_subsystem::NoticeDomain`（与原持 `DialogDomain` 同形），死会话未送达改直投 notice、级别 `Error`。验证：`cargo test` 的 `dead_sender_records_and_notices_without_send` 改查 notice 效果队列后绿
- [x] 4.2 `crates/missive-subsystem/src/vm/mod.rs`：`show_forward_dialog` 拆为 `show_forward_notice(level, text)`（直投 notice，**无 `DlgKey` 簿记、无同键撤旧**）与 `show_forward_select(id, spec)`（留 `DialogClient` 对账，design D7）；四个构造点按级别改道。验证：`cargo test -p missive-subsystem` 绿；`src/view/shell/missives_tests.rs:743` 的 Info 断言改查 notice 域后绿；新增断言「重复激活不撤走先前提示条」（spec delta 场景）

## 5. 收口

- [x] 5.1 删除 dialog 版 `tell_notice`，`Domains::notify_dialog` 删除恒为 `None` 的 `action` 参数（12 处 B1/B2 直调机械改写）。验证：`rg 'notify_dialog\(' src` 全部为单参调用，`cargo build --workspace` 绿
- [x] 5.2 删除 `notify_notice` 中对 dialog 的残留引用与 `notify_dialog` 路由分支的旧测试 `notify_dialog_routes_form_failure_and_tells_dialog`（新口测试已在 2.1 落地）。验证：`cargo build --workspace` 绿，`rg 'DialogSpec::Notice[^E]' src` 零命中
- [x] 5.3 收口回归：确认 12 处留 dialog、37 处迁 notice 的分派与 design D1 表一致。验证：`cargo test --workspace` 绿，`cargo clippy --workspace -- -D warnings` 无新增告警

## 6. 集成验证

- [x] 6.1 全量回归。验证：`cargo test --workspace` 与 `cargo clippy --workspace -- -D warnings` 全绿
- [x] 6.2 分派冒烟（三类样本，核对 design D1 分派表）：① 点 ⟳ 刷新资产且服务不可达 → **右下角**红条（info/warning/error 通道，10s 消亡）；② git 拉取成功 → **右下角** Info「拉取完成」（不再是居中红卡）；③ 目标仓下有 agent 会话时点 worktree 拉取 → **居中** `NoticeError` 卡，需手动点「关闭」。验证：三样本呈现位置/级别/关闭方式与分派表逐条一致

## Workflow follow-up

- Archive the change after the project's review requirements are satisfied.
- Verify the archived result.
