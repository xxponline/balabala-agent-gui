# Design

## Context

`retire-router-vml` 归档后，全仓 `src/crates/tests` 中提及退役词汇
（envelope / Router / view_model_layer / vml / service_manager / service_core）
的命中共 **177 处 / 54 文件**。探索期已按"对未来读者的信息量"分成四档
（动机见 proposal.md - Why）：

| 档 | 定义 | 量 | 本票处置 |
|---|---|---|---|
| T0 | 过期自述（"3.2 完成后移除本行"，条件已满足） | 2 | **删** |
| T1 | 失实注释（描述的机制已死，与现行代码矛盾） | ~6 | **改写为现状** |
| T2 | 纯考古（只讲已死之物，不含现状信息） | ~40 | **删** |
| T2n | 含考古词的测试名 | 3 | **改名**（断言零触碰） |
| T3 | `change <票名>` 溯源 tag（全仓既有惯例，14+ change 各 20-32 处） | ~120 | **骨架留**，仅清其正文中的死物叙述 |
| T4 | 误伤/活体（见下方白名单） | ~15 | **禁碰** |

**T4 白名单**（逐条已核实）：

- `crates/service-config/src/lib.rs` 的 `struct Envelope<T>` —— 配置文件自己的
  serde version/value 包装，与总线 Envelope 同名异物（该文件 6 命中里 5 个是它）；
- `tests/launcher_zone_guards.rs` 的 `VM_BUS_BANNED` 禁词表 —— 活守卫，
  `Envelope`/`Route::`/`Corr` 是被禁 token 而非引用；
- 解释**现状**的注释（"无 listener / 无泵入站"、"效果直取"、两态登记语义等）；
- `tests/log_guards.rs` 扫描面文档（记录当前守卫为何长这样）；
- `src/tabs_vm.rs` `#![allow(dead_code)]` 的豁免理由（归位面未接线的原因）。

**已核实的关键事实**：

- `contracts::shared::KIND_CLOSE` 全仓零活引用（唯一提及是
  `service_layer.rs:900` 的另一条注释）；
- `clear_all_sessions` 现行实现 = `close_port: Option<Arc<dyn ClosePort>>` 直调
  （`workspace-service/src/vm/mod.rs:518`），无 router 参与；
- 三个含考古词的测试名及其断言体位置已定位。

## Goals / Non-Goals

**Goals:**

- 注释面与退役后的代码现实一致：零过期、零失实。
- 纯考古句出清，其历史叙事由归档工件（`2026-12-08-retire-router-vml/`
  的 design.md、tasks.md 例外清单）承载，不在代码里双写。
- 一次可整体 revert 的单提交；行为零变化可证伪（测试/clippy/build 三门）。

**Non-Goals:**

- 不动 T3 的 change-tag 溯源惯例本身（tag 保留，只清 tag 正文里的死物叙述）。
- 不动 T4 白名单任何一条。
- 不做全仓注释风格/措辞统一（只处理退役词汇相关命中）。
- 不顺带重构测试逻辑——改名仅限函数名与紧邻文档注释。

## Decisions

**D1 · 档位取乙案（T0+T1+T2+T2n），弃甲案与丙案。**
甲案（只扫 T0+T1）会留下 ~40 处零信息考古句；丙案（连 T3 正文一起精简）
工程量大且与全仓 14+ change 的溯源惯例磨合，收益不成比例。乙案删净死物、
保惯例骨架。替代方案：按文件整片重写注释——否决，超出"扫除"性质、
diff 不可审。

**D2 · `KIND_CLOSE` 死常量同票删除，而非只删其注释。**
理由：pub const 不触发 dead_code 警告，留着 = 永久噪音且下一条注释还得
解释"为什么留"；删除受编译期保护（若有宏/反射式引用，`cargo build` 即失败）。
这是本票唯一非注释的代码删除，范围微扩已在 proposal 记录。

**D3 · T1 与 T2 的判定线：注释若在解释"这段代码为什么长这样"→ 改写为现状；
若只是陈述"过去有个 X"→ 整句删。**
例：`clear_all_sessions` 文档改写为"close 经 `close_port` 直调、缺位即
no-op"（保留其解释力）；"状态机自旧 Envelope 驱动版原样搬壳"（对现状零解释力）
→ 删。替代：T1 也直接删——否决，删掉会丢失"判决读本域投影、fire-and-forget"
这类仍成立的行为描述。

**D4 · 测试名改名三原则**：只改 `fn` 名与紧邻 doc；断言体零触碰（沿全仓
"期望值零改写"纪律）；改名后旧名 grep 全仓为空作为收口门。
新名去叙事化、留行为描述：
`git_op_finished_envelope_is_retired_and_op_notices_name_action` →
`git_op_finished_pushes_op_notices_naming_action`；
`embed_data_plane_bypasses_envelope` → `embed_data_plane_is_direct`；
`git_op_finished_payload_round_trips_and_envelope_has_no_corr` →
`git_op_finished_payload_round_trips`。

**D5 · 执行序 = 按档不按文件**：先 T0/T2n（机械删/改），再 T1（需逐处
改写、对照现行实现），再 T2（逐句判生死），最后全量验证门。
每档完成后 `cargo test` 一把，避免一次性大 diff 出错难定位。

**D6 · 验收门（可证伪）**：
1. `cargo test --workspace` 561/0 ×2（改名不改数）；
2. `cargo build` 零警告、`cargo clippy --locked` exit 0 且 warning ≤ 160；
3. 退役词汇 grep 复扫：剩余命中**逐条**落在 T3 tag 骨架或 T4 白名单内
   （产出对照清单，人工过目）；
4. `KIND_CLOSE` / 三个旧测试名全仓 grep 为空；
5. `openspec validate --all` exit 0。

## Risks / Trade-offs

- **[误伤活体] 扫 T2 时把仍解释现状的注释当考古删掉** → 缓解：D3 判定线 +
  逐文件过目（非批量正则删）；T4 白名单先行圈地。
- **[改名断历史] 测试改名后 git blame/历史检索断层** → 接受：三个函数名
  本身是噪音源，历史在归档工件与 commit message 里可溯。
- **[KIND_CLOSE 隐藏引用] 非常规引用方式（宏、include!）绕过 grep** →
  编译期兜底：删除后 `cargo build` 必须零警告通过。
- **[diff 膨胀] ~50 文件改动混入审查** → 缓解：D5 按档分批、每批独立可测；
  单提交但 commit message 按 T0-T2n 分组列明。

## Migration Plan

单提交、无部署序列、无数据迁移。回滚 = `git revert` 整个提交。
提交后若发现某条被删注释仍被引用（评论区/文档链接），从归档 change 的
delta/工件中取回原文补写——归档件是叙事的权威源。

## Open Questions

（无——档位、判定线、死常量、改名均已定案。）
