//! `detail` 域契约（阶段 A 迁移）：详情内容域数据 + 端口 trait + `Effect`。
//!
//! 端口形态：[`DetailVm`]（VM 端口：tell 命令 + 快照读口）；`Effect` 含
//! `OpenTab(PanelKey)` 形态（由宿主泵经 `TabsPort::open_tab` 执行）。

use std::any::Any;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::contract::file::ReadHandle;
use crate::contract::missive::MissiveInfo;
use crate::vocab::PanelKey;

/// 文件查看种类（认领分派结果；开签口与 registry 委托共用词汇）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileViewKind {
    /// `.rs` / `.lua` → 只读文本 viewer（`PureTextView`）。
    Text,
    /// `.md` → markdown viewer（`MdView`）。
    Markdown,
}


// ---------- 对象键（spec: entries 键泛化；design D5） ----------

/// 对象键：快照 entries 的身份（文件 = 路径、书信 = 链锚 id；两族互不
/// 串键 —— center-tabs 签族命名空间同源）。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ObjectKey {
    /// 文件（绝对路径即身份）。
    File(PathBuf),
    /// 书信（链锚 id 即身份；一链一签的锚点）。
    Missive(i64),
}


// ---------- entry 状态机（spec: state machine） ----------

/// entry 状态（spec 字面：Loading → Ready → Dirty / Failed）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EntryState {
    /// 读取中（`handle` = 服务侧句柄；`pct` 0-100，仅慢读有值）。
    Loading { handle: Option<ReadHandle>, pct: u8 },
    /// 内容就位（`content` 在 [`EntryView::content`]）。
    Ready,
    /// 磁盘上已变（chrome 常驻直到用户重载；无忽略、不自动重载）。
    Dirty,
    /// 读失败 / 校验拒绝 / 服务不可达（点名原因，绝不伪装空内容）。
    Failed { reason: String },
}

/// 回答流状态（change add-agent-ask-tool；spec: Answer submission is
/// single-flight / A failed submission keeps the answer for retry）。
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum AnswerFlow {
    /// 无在途、无错误（默认）。
    #[default]
    Idle,
    /// 提交在途 —— 域侧单飞闸（在途拒二次；成功后保持到链刷新落地）。
    InFlight,
    /// 上次提交失败（点名原因；框留文本由视图自理）。
    Failed(String),
}

/// entry 载荷（design D5 分形态：各持所需字段 —— 文件持内容/查看种类，
/// 书信持链/选中光标/回答流）。
#[derive(Clone, Debug, PartialEq)]
pub enum EntryBody {
    /// 文件形态：域持有的内容（Loading/Failed 为 `None`；关签即丢）+
    /// 查看种类（认领门分派结果）。
    File {
        content: Option<Arc<str>>,
        view: FileViewKind,
    },
    /// 书信形态：head→tail 有序全链 + 选中光标（task 2.2 落地构造）
    /// + 回答流（add-agent-ask-tool：单飞位/失败点名）。
    Missive {
        chain: Vec<MissiveInfo>,
        selected: i64,
        answer: AnswerFlow,
    },
}

/// 快照中的 entry 视图（view 只读这个）。
#[derive(Clone, Debug, PartialEq)]
pub struct EntryView {
    /// 三态（两形态共用：Loading → Ready/Failed；Dirty 仅文件形态）。
    pub state: EntryState,
    /// 形态载荷。
    pub body: EntryBody,
}

impl EntryView {
    /// 文件形态的内容（书信形态 = `None`；文件 viewer 兜底防御）。
    pub fn file_content(&self) -> Option<Arc<str>> {
        match &self.body {
            EntryBody::File { content, .. } => content.clone(),
            EntryBody::Missive { .. } => None,
        }
    }

    /// 文件形态的查看种类（书信形态 = `None`）。
    pub fn file_kind(&self) -> Option<FileViewKind> {
        match &self.body {
            EntryBody::File { view, .. } => Some(*view),
            EntryBody::Missive { .. } => None,
        }
    }
}

/// 版本化快照（读面单元；不可变，整体替换）。
#[derive(Clone, Debug, PartialEq)]
pub struct DetailSnapshot {
    /// 发布版本：每次落地 +1（单调）；watcher 以 `version > painted`
    /// 决定是否重绘（第一道门）。
    pub version: u64,
    /// 对象键 → entry 视图。
    pub entries: HashMap<ObjectKey, EntryView>,
}

impl DetailSnapshot {
    /// 文件 entry 读口（书信 entry 不落此键；文件 viewer / 测试共用）。
    pub fn file_entry(&self, path: &Path) -> Option<&EntryView> {
        self.entries.get(&ObjectKey::File(path.to_path_buf()))
    }
}

/// 观测计数（测试与诊断读口）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailCounters {
    pub opens: usize,
    pub open_asks: usize,
    pub reloads: usize,
    pub closes: usize,
    pub failed_sends: usize,
}


// ---------- 端口 trait ----------

/// 详情域效果（VM → 宿主执行）：开签。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    /// 请求宿主开一签（文件 / 书信链；`PanelKey` 已含 kind+key）。
    OpenTab(PanelKey),
}

/// 详情 VM 端口（tell 命令 + 快照读口）。
pub trait DetailVm: Send + Sync + Any + 'static {
    /// 当前版本化快照（`None` = 尚未发布过）。
    fn snapshot(&self) -> Option<Arc<DetailSnapshot>>;
    /// 当前快照版本（wake 第一道门比对键；未发布 = 0）。
    fn version(&self) -> u64;
    /// 打开文件（认领门在 VM 内；未认领零变化）。
    fn open(&self, path: PathBuf);
    /// 打开书信链签（一链一签去重在 VM 内）。
    fn open_missive(&self, anchor: i64);
    /// 关签联动：撤链 entry。
    fn close_missive(&self, anchor: i64);
    /// 提交回答（单飞在 VM 内；送达与记录在回答口）。
    fn answer(&self, id: i64, text: String);
    /// 重载（Dirty/Failed → Loading → Ready/Failed）。
    fn reload(&self, path: PathBuf);
    /// 关签联动：撤内容 + 停听/取消在途读。
    fn close(&self, path: PathBuf);
    /// 取本域效果队列（宿主泵经 `TabsPort::open_tab` 执行开签）。
    fn take_effects(&self) -> Vec<Effect>;
}

/// detail VM 端口键。
pub const DETAIL_VM_KEY: crate::skeleton::PortKey<dyn DetailVm> =
    crate::skeleton::PortKey::new("detail.vm");
