# Proposal

## Why

`retire-router-vml` 归档后，代码里遗留 ~177 处提及已退役词汇（envelope/Router/
view-model-layer/service-manager）的注释，其中一部分**已过期或失实**——例如
`clear_all_sessions` 的文档注释仍声称"经注入的 `router` 直发"，而实际实现早已
是 `close_port` 直调；两处 `TODO(…3.2)` 自述"完成后移除本行"而 3.2 早已完成。
失实注释比没有注释更坏：它让后来者按错误机制推理。纯考古句（"语义逐字对齐旧
envelope 版"）对未来读者零信息量，且其完整叙事已保存在归档 change 的
design/tasks 工件中。

## What Changes

按探索期定案的**乙案**分档扫除（分类表见 design.md）：

- **T0 过期自述（2 处）**：删除 `src/actor_runtime.rs` 与 `src/service_registry.rs`
  中"3.2 完成后移除本行"的 TODO——其条件已满足。
- **T1 失实注释（~6 处）+ 连带死代码**：修正仍描述已死机制的注释——
  `workspace-service/src/vm/mod.rs`（模块头 + `clear_all_sessions` 文档 ×2）、
  `src/service_layer.rs:899` 清场历史块，全部改写为描述现状（`close_port` 直调）；
  删除 `contracts::shared::KIND_CLOSE` 死常量（全仓零活引用，其文档自称
  "Envelope kind（追踪/分发用）"已无载体）。
- **T2 纯考古（~40 处 + 3 测试名）**：删除只叙述"已死之物"、不解释现状的句子
  （"状态机自旧 Envelope 驱动版原样搬壳""原 envelope 版靠信封 `from` 身份"
  "envelope ask + corr 台账退役"等）；三个测试名去考古化改名
  （`git_op_finished_envelope_is_retired_…`、`embed_data_plane_bypasses_envelope`、
  `…_and_envelope_has_no_corr`），**断言体零改写**。
- **T3 change-tag 骨架保留**：`change <票名>` 溯源 tag 是全仓既有惯例
  （14+ 个 change 各留 20-32 处），本票不动 tag 本身，只清理 tag 正文中的死物叙述。
- **T4 活体禁碰**：`service-config` 自有的 `struct Envelope<T>`（配置文件 serde
  包装，与总线无关）、`launcher_zone_guards` 的 `VM_BUS_BANNED` 禁词表（活守卫）、
  解释现状行为的注释（如"无 listener / 无泵入站"）、`log_guards` 扫描面文档、
  `tabs_vm` 的 `allow(dead_code)` 豁免理由。

**行为零变化**：不改任何执行路径、不改任何断言期望值；仅注释文本、测试函数名
与一个零引用常量。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

（无——本票不改变任何 spec 级行为；`.openspec.yaml` 声明 `skip_specs: true`）

## Impact

- **代码面**：~50 个注释块（`src/service_layer.rs` 37 命中中的约半数、
  `src/app.rs` 19 中的约半数、各服务 crate 零散分布）+ 1 个死常量删除 +
  3 个测试函数改名。
- **行为面**：零。`cargo test` 期望 561/0 不变（改名不改断言）；clippy/build
  面不新增警告。
- **风险**：极低——唯一非注释改动是删除零引用常量与改名测试函数；
  `KIND_CLOSE` 删除若意外存在宏/反射式引用，编译期即暴露。
