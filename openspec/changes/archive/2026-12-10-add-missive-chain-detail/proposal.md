# Proposal

## Why

书信(missive)今天只以右槽面板的行列表可见:点一条书信看不到它的正文,更看不到
它所属的因果链全貌。链(predecessor 线性链)承载一次任务交接的完整往返,是
agent 与人之间协作的叙事单元,但 GUI 没有任何地方展示"一条链的全貌"。下一期
还要在链内容里选中链内引用,这要求先把"整链详情"落成,且链必须以**可双向
导航**的形态进入 view-model。detail-content 域已有"内容数据主权 + 开签先于
内容 + 关签即丢 + 只读 viewer"的成熟模板(文件签纪律),书信链详情沿同一纪律
扩展即可,不需要新基建。

## What Changes

- **MissiveView 行可点击**(活跃行与已完成行同权):点击行 = 发起打开该书信
  所在链的详情签;面板自身的行列表显示不变,点击不触发任何服务操作。
- **DetailContentVM 受理书信打开意图**:经新增读 ask `GetChain` 向
  `MissiveService` 取整条链(回执 head→tail 有序、全节点全字段),VM 落成
  **双向链状态**(有序节点 + `selected` 光标)—— 后续签内引用跳转的结构基础。
- **一链一签**:签键 = 首点书信 id,终身不变;链内再点(面板行) = 激活该签
  并把 `selected` 切到目标节点,不另开签、不重取链。链加载在途时点到另一
  书信 = 各开各签(v1 不合签,竞态窗容忍同链双签)。
- **新只读 viewer `MissiveContentView`**(与 `PureTextView`/`MdView` 并列):
  v1 直接渲染链上全部内容(标题、from→to、状态、时间戳、正文);显示细化、
  签内引用跳转、行选中高亮下一期。
- **生命周期同构文件签**:签先开(loading 占位 `书信 #<id>`)内容后到;取链
  失败(未知 id / 工作区未绑定 / 超时)落错误态带原因;关签即丢链;在途回执
  落已关条目时静默弃。签标题 = 链头标题(邮件线程 subject 语义),落地前用占位。
- **center-tabs 加一族**(`MissiveChain`,id 直开管线,DebugSection 同款):
  落 center 槽、可关、关后重开全新。
- **BREAKING**(进程内接口,无用户可见行为变化):`DetailSnapshot` 的 entries
  键从 `PathBuf` 泛化为对象键 `File(PathBuf) | Missive(i64)`;detail-content
  增依赖 missive-service(contract DTO + actor 句柄,file-service 先例同款);
  `TabOpener` 开签口扩书信形态。

Out of scope: 签内引用点击跳转、链状态活刷新(v1 一次性取链)、面板行选中
高亮、显示样式细化、链内节点的操作面(claim/complete/finalize/delete 仍只在
既有 debug 调用面)、`MissiveInfo`/存储层数据模型改动。

## Capabilities

### New Capabilities

(无 —— 书信链详情归 detail-content 的"内容主权"演进,tab 结构归 center-tabs
既有签族模型,不另立近义能力。)

### Modified Capabilities

- `detail-content`: 认领面从"文件扩展名"扩到"书信链打开意图";内容主权从
  文件内容扩到对象内容(文件内容 | 书信链);新增一链一签去重、双向链状态、
  链取失败错误态、关签丢链;第三个只读 viewer,只读条款覆盖全部 viewer。
- `missive-view`: 行可点,点击 = 发起打开书信链详情签(不改面板自身显示,
  不触发服务操作)。
- `missive-service`: 新增链读 ask `GetChain`(整链有序回执、未知 id 显式
  错误),读操作不产生视图发布。
- `center-tabs`: 新增 `MissiveChain` 签族(id 直开、center 槽、可关、同锚
  id 去重)。

## Impact

- `crates/missive-service`: contract 增 `GetChain` ask 与链回执 DTO;service
  两头走链(store 的 `get` + `successor_of` 现成,无存储层改动)。
- `crates/detail-content`: entries 键泛化(对象键);链状态机
  (`chain: Vec<MissiveInfo>` + `selected`);`view/missive` 新 viewer;
  `DetailDomain::open_missive(id)` 命令与开签口书信形态;新增对
  missive-service 的依赖。
- `src`(shell): `MissiveHost` 窄缝增 `open_missive`;app 事件漏斗转达;
  `TabKind::MissiveChain` + 注册表行 + builder;tab 标题读链头标题。
- 测试: detail-content vm/view 无头测试(认领、去重、错误态、关签丢链)、
  missive-service 链读测试、shell 集成(点行开签/同链切选中)。
