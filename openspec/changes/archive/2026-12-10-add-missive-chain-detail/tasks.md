# Tasks

## 1. 服务端链读(missive-service)

- [x] 1.1 contract 增 `GetChain` ask 与链回执(全字段记录、head→tail 有序)
      与显式错误族(NotFound / NoWorkspace / Store;对齐既有 `OpError` 归因)。
      验证:`cargo test -p missive-service` 契约面测试绿,serde/形态随编译期过
- [x] 1.2 service 落链读处理:存储 `get` + `successor_of` 两头走链(D1),
      回执整链有序、含两面混态成员;链读零视图发布。验证:service 测试 ——
      中间成员取链回全链有序、未知 id / 未绑工作区回显式错误、链读期间订阅
      者零消息(spec: Chain reads reply the whole chain in order / fail
      explicitly 两需求场景)

## 2. detail-content 域链状态机

- [x] 2.1 entries 键泛化 `ObjectKey = File(PathBuf) | Missive(i64)`,
      EntryView 分文件/书信两形态(D5);消费点由编译期全部逼出。验证:
      既有 vm/view 测试适配后全绿,`cargo build --workspace` 绿
- [x] 2.2 `DetailDomain::open_missive(anchor)` 命令 + 链落地链路:开签口书信
      形态先开签(loading),`GetChain` ask 自持 5s 截止(D7),落地
      `chain: Vec<MissiveInfo>` + `selected = anchor`(D2)。验证:vm 无头测试 ——
      签先开内容后到、链 head→tail 有序、selected 初值为锚 id
- [x] 2.3 一链一签去重(D3):链含目标 id = 激活该签 + selected 翻转、不重取;
      同锚重复意图 = 选中既有签、零二读;链在途点另一 id = 各开各签不合并。
      验证:vm 测试三用例(spec: One chain is shown in one tab 三场景)
- [x] 2.4 错误与关闭生命周期:未知 id / 超时 / 服务句柄缺席 → Failed 带原因
      不空显;关签丢链、在途回执落已关条目静默弃、重开重新取。验证:vm 测试
      四用例(spec: Read failures / Closing the tab 两需求链场景)

## 3. MissiveChainView 只读 viewer(detail-content view/missive)

- [x] 3.1 第三只读 viewer:v1 全量渲染链(标题、from→to、状态、时间戳、正文)
      + loading / 错误态;模块头文档随更。验证:view 无头测试(ElementSnapshot)——
      loading 态、链全字段渲染、错误态带原因三用例绿
- [x] 3.2 签标题 = 链头标题,落地前占位 `书信 #<id>`(D6);只读纪律:键入不改
      内容、无保存口(spec: All viewers are read-only)。验证:view 测试 ——
      标题两阶段(占位→链头标题)与键入后快照不变断言绿

## 4. shell 装配与点击链路

- [x] 4.1 `MissiveHost::open_missive(id)` 窄缝 + 面板行 on_click(活跃行与
      已完成行同权)+ app 漏斗转达 `DetailDomain::open_missive`(D4)。
      验证:shell 测试 —— 点行发出 open 意图、面板行列表不变、missive
      服务操作计数零(spec: missive-view 两需求场景)
- [x] 4.2 `TabKind::MissiveChain` + 注册表行(center 槽 / 可关 / id 直开)+
      builder 建 view + 开签口书信形态接排水泵(D6)。验证:集成测试 ——
      开签落 console 之后、锚 id 与文件路径同串不串签、关签重开全新
      (spec: center-tabs 三场景)
- [x] 4.3 点行全链路:点行开签 → 链渲染 → 同链另一行切 selected 不开二签 →
      关签丢链重开重新取。验证:一条 shell 集成用例走完整流,`cargo test
      --workspace` 全绿

## Workflow follow-up

- 归档前处理 design.md Open Questions:detail-content 主 spec 的 Purpose 文字
  扩到对象内容(按规则直改主 spec,动手前单独向用户确认)。
- Review 满足后走 `/opsx-archive` 归档本 change。
