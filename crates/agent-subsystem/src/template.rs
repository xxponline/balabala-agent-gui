//! Agent template model (change `add-agent-templates`, design D1/D5).
//!
//! 工作区级会话启动配方：稳定 id、唯一名称、仅作标签的类型、主系统提示词、
//! 十个工具开关与信任位。Default 模板在内存中合成（id 0），永不落盘。

use serde::{Deserialize, Serialize};

/// 模板身份：0 保留给 Default，自定义模板 id >= 1。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TemplateId(pub u64);

impl TemplateId {
    /// Default 模板的保留 id。
    pub const DEFAULT: TemplateId = TemplateId(0);

    pub fn is_default(self) -> bool {
        self.0 == 0
    }
}

impl std::fmt::Display for TemplateId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// 模板类型：仅分类标签，不施加任何预设。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TemplateKind {
    Explorer,
    Implementer,
    Reviewer,
    #[default]
    Customization,
}

impl TemplateKind {
    pub const ALL: [TemplateKind; 4] = [
        TemplateKind::Explorer,
        TemplateKind::Implementer,
        TemplateKind::Reviewer,
        TemplateKind::Customization,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TemplateKind::Explorer => "explorer",
            TemplateKind::Implementer => "implementer",
            TemplateKind::Reviewer => "reviewer",
            TemplateKind::Customization => "customization",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TemplateKind::Explorer => "Explorer",
            TemplateKind::Implementer => "Implementer",
            TemplateKind::Reviewer => "Reviewer",
            TemplateKind::Customization => "Customization",
        }
    }
}

/// 模板工具开关（pi 内置 8 个 + 外部注入 3 个）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSwitches {
    pub read: bool,
    pub bash: bool,
    pub powershell: bool,
    pub edit: bool,
    pub write: bool,
    pub grep: bool,
    pub find: bool,
    pub ls: bool,
    pub ask_user: bool,
    pub handoff_to_implement: bool,
    /// change add-common-missive 3.1：`common_missive` 注入工具开关；
    /// serde default 让旧配置文件（无此字段）加载为关闭。
    #[serde(default)]
    pub common_missive: bool,
}

impl Default for ToolSwitches {
    fn default() -> Self {
        Self {
            read: false,
            bash: false,
            powershell: false,
            edit: false,
            write: false,
            grep: false,
            find: false,
            ls: false,
            ask_user: false,
            handoff_to_implement: false,
            common_missive: false,
        }
    }
}

impl ToolSwitches {
    /// 内置工具（按稳定顺序）。
    pub fn builtin_tool_names(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        for (on, name) in [
            (self.read, "read"),
            (self.bash, "bash"),
            (self.powershell, "powershell"),
            (self.edit, "edit"),
            (self.write, "write"),
            (self.grep, "grep"),
            (self.find, "find"),
            (self.ls, "ls"),
        ] {
            if on {
                out.push(name);
            }
        }
        out
    }

    /// 外部注入工具（按稳定顺序）。
    pub fn injected_tool_names(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.ask_user {
            out.push("ask_user");
        }
        if self.handoff_to_implement {
            out.push("handoff_to_implement");
        }
        if self.common_missive {
            out.push("common_missive");
        }
        out
    }

    /// `--tools` 允许列表：内置工具在前，注入工具在后。
    pub fn allowlist(&self) -> Vec<&'static str> {
        let mut out = self.builtin_tool_names();
        out.extend(self.injected_tool_names());
        out
    }

    /// 是否没有任何工具启用。
    pub fn all_off(&self) -> bool {
        self.allowlist().is_empty()
    }
}

/// 模板（完整启动配方）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTemplate {
    pub id: TemplateId,
    pub name: String,
    pub kind: TemplateKind,
    /// 空串 = 不加 --system-prompt，沿用 pi 默认。
    pub system_prompt: String,
    pub tools: ToolSwitches,
    pub trusted: bool,
}

/// 服务解析模板后交给会话工厂的启动配方（consumed at spawn）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchRecipe {
    pub trusted: bool,
    pub system_prompt: String,
    pub tools: ToolSwitches,
}

impl AgentTemplate {
    pub fn recipe(&self) -> LaunchRecipe {
        LaunchRecipe {
            trusted: self.trusted,
            system_prompt: self.system_prompt.clone(),
            tools: self.tools,
        }
    }
}

/// 内存合成的 Default 模板（design D1）：id 0、`Default`、customization、
/// 空提示词、read/bash/edit/write + ask_user + handoff_to_implement +
/// common_missive、trusted = true。
pub fn default_template() -> AgentTemplate {
    AgentTemplate {
        id: TemplateId::DEFAULT,
        name: "Default".to_string(),
        kind: TemplateKind::Customization,
        system_prompt: String::new(),
        tools: ToolSwitches {
            read: true,
            bash: true,
            powershell: false,
            edit: true,
            write: true,
            grep: false,
            find: false,
            ls: false,
            ask_user: true,
            handoff_to_implement: true,
            common_missive: true,
        },
        trusted: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_template_carries_expected_recipe() {
        let t = default_template();
        assert_eq!(t.id, TemplateId(0));
        assert_eq!(t.name, "Default");
        assert_eq!(t.kind, TemplateKind::Customization);
        assert_eq!(t.system_prompt, "");
        assert!(t.trusted);
        assert_eq!(
            t.tools.allowlist(),
            vec![
                "read",
                "bash",
                "edit",
                "write",
                "ask_user",
                "handoff_to_implement",
                "common_missive"
            ]
        );
        assert!(!t.tools.powershell);
        assert!(!t.tools.grep);
        assert!(!t.tools.find);
        assert!(!t.tools.ls);
    }

    #[test]
    fn tool_switches_round_trip_serde() {
        let tools = ToolSwitches {
            read: true,
            bash: false,
            powershell: true,
            edit: false,
            write: true,
            grep: false,
            find: true,
            ls: false,
            ask_user: true,
            handoff_to_implement: false,
            common_missive: true,
        };
        let text = serde_json::to_string(&tools).expect("serialize");
        let back: ToolSwitches = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(back, tools, "每个开关单独往返（11 个）");
        assert_eq!(
            tools.allowlist(),
            vec!["read", "powershell", "write", "find", "ask_user", "common_missive"]
        );
    }

    /// change add-common-missive 3.1：旧配置（无 `common_missive` 字段）
    /// 加载为关闭，不报错。
    #[test]
    fn legacy_tool_switches_load_common_missive_off() {
        let legacy = r#"{
            "read": true, "bash": false, "powershell": false, "edit": false,
            "write": false, "grep": false, "find": false, "ls": false,
            "ask_user": true, "handoff_to_implement": true
        }"#;
        let tools: ToolSwitches = serde_json::from_str(legacy).expect("legacy config loads");
        assert!(!tools.common_missive, "缺字段 = 关闭");
        assert!(tools.ask_user && tools.handoff_to_implement);
        assert!(
            tools.injected_tool_names() == vec!["ask_user", "handoff_to_implement"],
            "旧配置不带 common_missive"
        );
    }

    #[test]
    fn template_kind_is_label_only_round_trip() {
        let mut t = default_template();
        t.id = TemplateId(3);
        t.name = "explorer".into();
        t.kind = TemplateKind::Explorer;
        let text = serde_json::to_string(&t).expect("serialize");
        let back: AgentTemplate = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(back, t);
        assert_eq!(back.system_prompt, "");
        assert_eq!(back.tools, default_template().tools);
    }
}
