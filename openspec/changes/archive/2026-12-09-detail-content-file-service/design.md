# Design

## Context

现状与约束（动机见 proposal.md - Why）：

- 两面板（`center/editor_panel.rs`、`center/md_panel.rs`）构造期同步 `fs::read_to_string`，内容快照困在 view 内部——IO 在 view、无异步、无外部改动感知。
- 既有模板三件：**asset-kameo 三块模板**（contract / service / vm+view，kameo VM actor = 单写者 + 版本化快照 + `ActorRef<服务>` 注入 + `Shared` 推口）、**DomainHandles（spec R2）**（构造期注入域句柄——registry 静态 `build` 跑在 app update 租约内读不到 app，句柄必须装配期克隆下传）、**接口先例**（`AssetHost` 等：trait 定义在库 crate、实现在 `src/shell`、构造期注入；面板只表达语义不触 `TerminalApp`）。
- `TabSurface::note_layout` 是 D20 既有**唯一回边**（布局 → 账本对差回写）；`on_removed` 钩子已空（dedup 表退役）。
- kameo 模板纪律：有界信箱 try-send fail-fast、嵌入式 oneshot 回执、裸 spawn 无 supervision、crash 只上报不拉起。

## Goals / Non-Goals

**Goals:**
- 数据主权翻转：内容长期住 `DetailContentVM`；file-service 只管 IO/监听，不持内容；view 只渲染。
- 异步读路：快读直返、慢读 Pending+进度、句柄可取消、读完挂变动监听。
- 三个跨域点全部走**接口**（本票术语；旧称"窄缝"），依赖方向不倒挂。
- 行为契约按决议清单收敛（proposal 附录 #1-#8），清单外零变化。

**Non-Goals:**
- Save（挂账 #2，未决；有 save 才谈"保存解除 Dirty"）。
- 编解码（codec 留空位，不进 API）；文件超大阈值/分页渲染策略（首版整读）。
- TabsVM/焦点/槽位结构改动（center-tabs 既有签语义原样）。
- 「窄缝」存量 26 文件扫词（挂账 #1，另票）。

## Decisions

**D1 · 走线（决议 #1）**：AssetVM 只发起 Tell（轻量通知，仅 path）→ 数据直落 DetailContentVM → 开签经注入的 Tabs 开签口（接口）。
备选"AssetVM 拿数据再开签"否决：content 穿第三方 VM 转手，撞 P1"跨域数据不经第三方 VM 转手"红线。

**D2 · 先开签（决议 #2）**：Tell 受理即开签，entry 状态机 `Loading{handle,pct} → Ready{content} → Dirty → Failed{reason}`。
备选"Ready 才开签"否决：慢读进度无显示面，且偏离现状"认领即开签"时序。重复点击 = 账本命中臂 select + refocus，VM 不再 Ask（Loading 在途去重）。

**D3 · 关签 unwatch 走账本单一回边（决议 #3）**：`TabSurface::note_layout` → `TabsVM::reconcile` 摘成员时，壳对 File 族键顺手 Tell `VmUnwatch{path}`；VM 丢内容 + Tell file-service 停监听/取消在途读。
备选"view on_removed 回入"否决：3.5/D20 整票退役过的回边复活，且 `set_center` 整体置换/拖拽换位不触发 on_removed——语义有洞；账本对差看得见全部生死。

**D4 · 认领门 + 分派全归 detail-content（决议 #4）**：`.rs/.lua/.md` 认领与 `md→MdView / rs、lua→PureTextView` 分派是同一份知识，一处收口在 detail-content（纯函数 + VM 门卫）；`center/registry` 的 `claims_file`/`build_file` 反向委托它（或开签口实现侧取其分派结果），registry 只留"族→槽位/pinned/建面"壳策略。
备选"认领留壳"否决：知识裂两半必漂移。`Unclaimed object opens nothing` 的 spec 落点随迁 detail-content。

**D5 · 命名（决议 #5）**：`EditorPanel → PureTextView`（原拟 `TextView` 与 `gpui_kit::component::text::TextView` 撞名——该组件正是 MdView 渲染要用的，改名就地消灭冲突，不留 import 别名暗坑）；`MdPanel → MdView`。住 `detail-content/src/view/{text,md}`。

**D6 · 失败可见（决议 #6）**：读失败/校验拒绝 = `Failed{reason}` 错误页。现状"认领已发生、内容为空"改写——空文件与读挂了不再混淆。校验（存在/权限/非文本）由 file-service 并入 `Open` 回执，不单独立动词。

**D7 · chrome 契约（决议 #7）**：仅 [重载] 按钮；Dirty 常驻不自动重载、无忽略按钮；`FileChanged` 多次到达幂等保持一格 chrome。重载复用 entry 状态机（Dirty→Loading→Ready/Failed），content 无本地编辑无丢失风险。理论第二条解除 Dirty 的路径（保存）挂账 #2，本轮不含。

**D8 · file-service 纯读路（决议 #8）**：contract 五动词 `Open / Progress / Cancel / Watch / Unwatch`；save、codec 不进 API（模块文档标"预留方向"），将来加 save = 纯增量。数据主权条款：服务侧长期状态只有 `{path → Reading/Watching}`，内容交付即弃。

**D9 · crate 结构（三块模板拆两 crate）**：

```
 crates/detail-content/                 crates/file-service/
 ├── contract? (typed 消息经 file-service::contract)  ├── src/contract/   消息词汇
 ├── src/vm/     DetailContentVM (kameo actor)        ├── src/local-file/ work thread: open/validate/watch
 │             DetailDomain 句柄 (GUI 唯一入口)       └── src/service/    kameo actor: 状态表 + 取消表
 └── src/view/   common/(chrome) text/ md/
```

依赖单向：detail-content → file-service（contract）；`src/`（二进制）→ 两者。file-service **零 GUI 依赖**（不碰 gpui-kit）。asset 三块是一 crate 一域；本域 vm+view 与 service 分居两 crate，因 file-service 是跨域共享底座（将来 save/codec 都是它）。

**D10 · kameo 形态照抄 asset 模板**：`DetailContentVM` = `ActorRef<FileService>` + `me` + `Shared` 推口 + 版本化快照（内容 `Arc<str>` 过路廉价）；入站命令一律 tell（try-send fail-fast 判受理）；file-service 单 work thread 跑 IO（"spawn_task 不得内联"同款纪律），慢读进度/完成/变更 = 对 VM 的 effect tell；crash 只上报。

**D11 · 接口清单**（trait 定义侧 → 实现侧，均构造期注入）：

| 接口 | 定义侧 | 实现侧 | 动词 |
|---|---|---|---|
| Tabs 开签口 | detail-content | `src/shell` | `open_detail_tab(path, view_kind)`（组 TabKey → `TabsVM::open_tab`） |
| AssetVM 打开注入口 | asset-service | `src/shell`（或复用 `AssetHost::open_object` 转发） | `open_file(path)`（壳转发 Tell DetailContentVM） |
| `DetailDomain` | detail-content | —（句柄，spec R2 模式） | 读快照 / `reload` 命令 |
| file-service typed 消息 | file-service::contract | —（kameo 消息） | D8 五动词 |

**D12 · 快照与内容载体**：`map<path, Entry>`；快照 = `{version, entries: {path → {state, content: Option<Arc<str>>, dirty}}}`，视图按 path 取自己那份；重载/新内容 = bump version + notify；view 侧 `EditorState`/`TextViewState` 是渲染基材（view 本地派生态，VM 数据的投影），Reload 时重建。

## Risks / Trade-offs

- [慢读期间关签] → D3 链路含"取消在途读"（file-service `Unwatch` 兼做 cancel，spec 场景钉住）。
- [watcher 事件风暴（保存器连写）] → dirty 幂等、chrome 不叠（spec 场景钉住）；通知节流在 service 侧。
- [先开签 + 门卫在 VM 的时序] → VM 先查认领再开签，未认领连 Tabs 开签口都不调（未认领无任何可见变化，spec 钉住）。
- [内容双份（VM `Arc<str>` + view Rope）] → 内存 ×2 的取舍：换取 view 零 IO、重载语义简单。超大文件分页/虚拟化 Non-Goal。
- [registry 反向委托 detail-content] → 依赖方向 `src/` → crate 不倒挂；委托点只借纯函数，不把壳策略泄进 crate。
- [tab_tests 797 行重写面大] → 驱动缝重写不可避免；期望值改写逐条对照 proposal 附录决议清单，对不上 = 事故停下报（验收口径）。
- [on_removed 空钩子四面板同款注释链] → 本票随面板搬迁顺手清（死字段 `app`/`panel_id`、空钩子注释随迁或删）；其余面板（Settings/LogViewer）不动。

## Migration Plan

整票 D1 整对迁移（大爆炸，无双通路过渡缝），站序：

1. **crate 脚手架**：`file-service`（contract → local-file → service actor）、`detail-content`（vm → view 目录）。
2. **file-service 读路**：Open 三态/Cancel/Watch/Unwatch + work thread + 变更通知；kameo 模板纪律逐项落。
3. **DetailContentVM**：entry 状态机、快照发布、重载/unwatch 命令、Tabs 开签口注入。
4. **view 搬迁改名**：`PureTextView`/`MdView` + common chrome；构造期读盘拆除，改绑 `DetailDomain`。
5. **壳接线**：DomainHandles 增 `detail`；开签口/打开注入口实现在 `src/shell`；registry 委托认领/分派；`note_layout/reconcile` 转发 `VmUnwatch`。
6. **入口换轨**：AssetVM Tell 链上线，旧 `open_object` 文件臂下线（签名收缩/删）。
7. **测试迁移**：tab_tests 驱动缝重写 + 决议清单对照；新增状态机/取消/监听/进度测试。
8. **验收门**：测试全绿 ×2、build 零警告、clippy 不回退、grep 门（旧面板名/旧链路注释清零）、`openspec validate --all`。

回滚：整票 revert（提交边界按站序切分，出问题回退最后接线站即可）。

## Open Questions

- **Save 是否需要**（挂账 #2）：若定案加 save，`Dirty` 解除多一条"保存覆盖"路径，file-service 增 Save 动词（纯增量，不动本轮契约）。
- **codec 形态**：留空位即可，等第一个真实编码需求再设计。
- **超大文件阈值**：`Pending` 的"费时"判据首版用启发式（大小/耗时采样），阈值调优留运行期。
