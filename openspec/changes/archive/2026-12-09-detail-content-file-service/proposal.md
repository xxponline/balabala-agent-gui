# Proposal

## Why

文件查看的两个面板（`EditorPanel`/`MdPanel`）今天是**构造期同步读盘的快照面板**：内容数据困在 view 内部，读盘 IO 发生在 view 构造里（三层纪律里 IO 不该在 view），无异步、无进度、无外部改动感知，文件在磁盘上变了面板也不知道。目标结构把数据主权翻转过来：**内容长期住 VM（`DetailContentVM`），IO/监听归纯服务（`file-service`），view 退化为只渲染**——同时给出大文件慢读的异步开读通道（句柄可取消、进度定时上报、读完挂变动监听）。

## What Changes

- **新增 `detail-content` crate**（vm + view 两块）：
  - `src/vm`：`DetailContentVM`（kameo 域 actor，asset-kameo 三块模板）长期持有 `map<path, entry>`；entry 状态机 `Loading{handle,pct} → Ready{content} → Dirty → Failed{reason}`；经注入的「Tabs 开签口」（接口，壳实现）开签。
  - `src/view`：吸收现有两面板——`md::MdView`（原 `MdPanel`）、`text::PureTextView`（原 `EditorPanel`，改名避 `gpui_kit::component::text::TextView` 撞名）；view 只渲染，经 `DetailDomain` 句柄读快照/发命令（spec R2 模式）。
  - `src/view/common`：顶栏 chrome——"文件已在磁盘上改变 **[重载]**"，**无忽略按钮**，Dirty 常驻直到用户重载。
- **新增 `file-service` crate**（纯服务，无 GUI 依赖）：`src/local-file`（work thread 跑 open/validate/watch；save、codec 为预留方向，不进 API）+ `src/service`（kameo actor）。
  - 契约五个动词：`Open / Progress / Cancel / Watch / Unwatch`；`Open` 回执三态 `Ready{content,handle} | Pending{handle} | Failed{reason}`（有效性校验并入回执，不单独立动词）。
  - **数据主权条款**：服务不长期保存读出的内容，只保存 `{path → Reading/Watching}` 状态；内容长期住 VM。
- **入口换轨（行为变化，见验收口径）**：
  - 资产树打开文件：Action 经 AssetVM 注入口**只发起 Tell**（轻量通知，仅 path）→ 数据直落 DetailContentVM，不经 AssetVM 转手（P1 红线侧安全）。
  - **先开签**：Tell 受理即开签，view 显示 Loading+进度，Ready 填内容。
  - **关签 → unwatch**：账本单一回边（`TabSurface::note_layout` → `TabsVM::reconcile`）对 File 族键顺手 Tell `VmUnwatch`；VM 丢内容 + 服务停监听/取消在途读。不新增第二条回边，view 零出边。
  - **认领门 + md/text 分派全归 detail-content**（一份知识一处收口）；`center` 注册表的 `claims_file`/`build_file` 反过来委托它。
- **失败可见（行为变化）**：读盘失败/校验拒绝 = `Failed{reason}` 错误页，不再是"内容为空"白屏。
- **验收口径**："决议清单外零变化"——测试驱动缝随入口换轨重写，期望值改写必须逐条对得上本 change 决议的行为变化清单（proposal 附录），对不上的改写 = 事故，停下报。

## Capabilities

### New Capabilities

- `detail-content`: 文件详情内容域——内容数据主权（长期住 VM）、entry 状态机（先开签、Loading/Ready/Dirty/Failed）、认领门与 md/text 分派、变更 chrome 契约（仅[重载]、Dirty 常驻、不自动重载）、关签 unwatch、只读 view 契约（PureTextView/MdView 双态、md 切换钮）。
- `file-service`: 文件服务域——读路五动词（Open/Progress/Cancel/Watch/Unwatch）、Open 三态回执（校验并入）、句柄可取消、慢读进度上报、读完挂变动监听、不长期持内容（数据主权）。

### Modified Capabilities

- `center-tabs`: 需求迁出到 detail-content（read-only Rust/Lua viewer handler、markdown viewer handler、markdown view toggle、Unclaimed 场景）；"Default-open dispatch" 的文件臂改述为经 detail-content 域开签；"Duplicate objects" 追加关签触发 unwatch 的联动语义说明（去重语义本体不变）。

## Impact

- **新 crate**：`crates/detail-content`（vm+view，依赖 gpui-kit + file-service contract）、`crates/file-service`（contract+service+local-file，无 GUI 依赖）。
- **代码迁移/改名**：`src/center/editor_panel.rs` → `detail-content/src/view/text`（`PureTextView`）、`src/center/md_panel.rs` → `detail-content/src/view/md`（`MdView`）；构造期 `fs::read_to_string` 出 view。
- **壳侧接线**：`DomainHandles` 增 `detail` 句柄；`TabSurface::note_layout`/`reconcile` 处转发 `VmUnwatch`；AssetVM 注入口（接口）；Tabs 开签口（接口）注入 DetailContentVM；registry 委托 detail-content 做认领/分派。
- **行为契约变化**（验收口径的对照清单，共 3 项）：① 读失败从"空内容"变 `Failed` 错误页；② 关签新增 unwatch/丢内容联动；③ 慢读新增 Pending+进度中间态。其余行为零变化。
- **测试**：`src/center/tab_tests.rs`（viewer/md 面板 797 行）驱动缝随入口换轨重写；期望值改写逐条对账上述清单。
- **挂账（票外）**：Save 概念未决（不进本轮）；「窄缝」→「接口」术语存量扫词另议。

## 附录：验收对照清单（决议 #1-#8）

1. 走线：AssetVM 只发起 Tell；content 直落 DetailContentVM；开签经注入的 Tabs 开签口。
2. 时机：先开签（受理即开，Loading→Ready）。
3. 关签：账本单一回边顺手 Tell VmUnwatch，不新增回边。
4. 门卫：认领 + 分派全归 detail-content，registry 委托。
5. 命名：`PureTextView` / `MdView`，住 `detail-content/src/view/{text,md}`。
6. 失败：`Failed{reason}` 错误页。
7. chrome：仅 [重载]，Dirty 常驻，不自动重载，无忽略。
8. API：file-service 纯读路五动词；校验并入 Open 回执；save/codec 不进 API。
