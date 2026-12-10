# Design

## Context

书信链今天只有面板行视图(MissiveVM 镜像 `MissiveSnapshot` 两面:活跃/已完成),
链结构在服务端 = `MissiveInfo.prev` 线性前驱链 + store `get`/`successor_of`
(至多一后继,`PredecessorHasSuccessor` 守线性)。detail-content 域已有文件签
全链纪律:认领门(`claim_file`)→ 开签口(`TabOpener`/`QueueOpener`)→
app 排水泵 → `TabsVM::open_tab`;内容主权住 VM(EntryView 三态),view 只渲染。
`MissiveService` 的订阅推口是**单订阅者**(`subscriber: Option<VmHandle>`)。
点击缝先例:asset 树点击 → `app.open_object` → `domains.detail.open(path)`;
面板宿主窄缝 `MissiveHost`(库 crate 不持 GUI 类型)。动机与范围见
proposal.md;行为合同见 specs 四份 delta。

## Goals / Non-Goals

**Goals:**
- 点行 → 链详情签的全链路遵守既有纪律:view 零服务、VM 单写者、签先开
  内容后到、关签即丢、开签唯一实现不旁路。
- 链在 VM 内自落地起就是**可双向导航**的结构(后续签内引用跳转只改显示层)。
- 服务端零存储改动;发布快照面零改动。

**Non-Goals:**
- 签内引用点击跳转、行选中高亮、显示样式细化(下一期)。
- 链活刷新(一次性取链;关签重开即新链)、同链双签合并。
- `MissiveInfo`/store 数据模型改动、`GetChain` 进 debug 调用面。

## Decisions

**D1 链数据面 = `GetChain` 读 ask,回执 head→tail 有序 `Vec<MissiveInfo>`,
显式错误(NotFound / NoWorkspace / Store)。**
单订阅者推口决定 DetailContentVM 不能搭 MissiveVM 订阅的便车(再发
`WatchReq` 会顶掉面板推口),取链必须是独立 ask —— 与"VM 向服务请求整链"
的意图一致。存储层现成 `get` + `successor_of`,两头走链 O(链长),无存储改动。
备选:(a) 从 `GetState` 快照重建 —— 否:快照是面板的视图投影(两面切分),
把其形状耦合进 detail 域,且绕开了"向服务请求"的显式读面;(b) 订阅改多订阅
者 —— 否:为一次性读改动发布面,超出本期。

**D2 双向链的载体 = VM 状态,不动数据模型。**
每签 entry 持 `chain: Vec<MissiveInfo>`(head→tail 有序)+ `selected: i64`
(初值 = 点中的 id);双向 = 邻位(index±1),`prev`/`next` 皆可推导。不给
`MissiveInfo` 加 `next`、不改存储 —— 线性前驱链已是双向可走的真值,加字段
会涟漪进面板行 DTO 与发布快照。备选:回执节点表带显式 prev/next 指针 ——
可做但零行为增益,有序 Vec 即链;真要指针形态由 VM 内部视图提供。

**D3 一链一签 = 键为锚 id,去重为"链含 id"扫描。**
TabKey = 首点书信 id(字符串),落地前后不变(账本身份不可中途迁移)。去重:
DetailContentVM 单写者扫已落地 entries,谁的 chain 含目标 id = 激活该签 +
`selected` 翻到目标,**不重取链**。不在点击时解析链头 —— 点击只有 id,链头
要问服务;"链含 id"等链落地一比便知。竞态:链在途时点另一 id 无从判同链 →
各开各签(spec 已钉"不合并")。备选:点击时先取链头再开签 —— 否:开签被
取链阻塞,违反"签先开内容后到";锚 id 落地后换成链头 id —— 否:TabKey
迁移账本不支持,无行为收益。

**D4 点击缝 = `MissiveHost::open_missive(id)` → app → `DetailDomain::open_missive(id)`。**
open_object 先例同款(shell 级组合,视图不触服务/他域 VM)。面板是库 crate,
只认 `MissiveHost` 窄缝;app 转达一条轻量 tell 命令。**不经 MissiveVM**:
v1 面板无选中联动,绕道只是加一跳;待"签内选中 → 行高亮"需求出现,再让
MissiveVM 承载选中态并经 VM 间轻量通知转达(view-model 纪律现成语义)。

**D5 entries 键泛化:`ObjectKey = File(PathBuf) | Missive(i64)`,entry 分形态。**
`DetailSnapshot.entries` 变 `HashMap<ObjectKey, EntryView>`:文件形态
(content/`FileViewKind`/Dirty/监听语义)与书信形态(chain/selected)各持
所需字段。生命周期纪律同构:关签即丢、在途回执落已关条目静默弃、Failed
带原因不空显。**BREAKING** 但全在进程内,键泛化由编译期逼出全部消费点。

**D6 开签口与签族。**
`TabOpener` 增书信形态(`open_missive_tab(anchor: i64)`,与文件形态同队列
同排水泵);`TabKind` 增 `MissiveChain`,注册表加一行(center 槽、非 pinned、
可关),builder 从 TabKey 解锚 id 建 `MissiveChainView`(detail-content
`view/missive`,与 `PureTextView`/`MdView` 并列)。id 直开管线(DebugSection
同款),不走 `OpenObject` 认领。签标题 = 链头标题(邮件线程 subject 语义),
落地前占位 `书信 #<id>` —— 签条/面板读 `DetailSnapshot` 同一读口取标题。

**D7 依赖方向:detail-content → missive-service(contract DTO + actor 句柄)。**
file-service 先例同款;`MissiveInfo`/链回执/错误族直接复用 contract,不复制
DTO、不下沉 contracts crate。ask 自持截止时限 = `VM_ASK_TIMEOUT` 同款(5s),
超时落 Failed。服务句柄缺席(未装配)走同一错误臂。

## Risks / Trade-offs

- [同链双签竞态窗(链在途时点同链另一节点)] → spec 明确钉"不合并、各开各签",
  不留模糊;下期若要合签,合并判决收在 VM 链落地时刻(扫 loading entries),
  对外行为只改一条 spec 场景。
- [链视图不随链变化刷新(链在途增长/被删)] → 一次性取链是本期明示范围;
  关签重开即取新链,不引入半套刷新。
- [detail-content 与两个服务交往,耦合面扩大] → view-model 纪律允许"一个
  VM 与多个服务交往(跨域双关联)";耦合只经 contract 类型与 ask,零共享状态;
  服务缺席有显式错误臂,不 panic。
- [长链 v1 全量渲染的体量] → 线性交接链现实很短;显示细化在下一期自然收敛,
  不预支复杂度。

## Migration Plan

无部署面。进程内迁移一次性:键泛化(D5)与 `TabOpener` 扩口(D6)由编译期
逼出全部消费点,单票原子落地;回滚 = revert 本 change。spec 归档随
`/opsx-archive` 常规流程。

## Open Questions

- detail-content 主 spec 的 Purpose 文字("Owns file detail content...")按
  规则须**直改主 spec** 才能扩到对象内容 —— 不阻塞实现与任务分解,归档期
  一并处理(或届时单独确认)。
