//! `PiAgentShell`: 进程内嵌入 pi-shell-rs 的 AgentEntity 实现（design D1/D2）。
//!
//! 生命周期:
//!   new(name, cwd) --EmbeddedApp::spawn--> pi --mode rpc 子进程 (带 cwd)
//!   poll()         <--take_ansi--        embed 帧 (ANSI) -> vt100 parser
//!   send_key/send_text --> embed 注入通道 (UiEvent::Key)
//!   shutdown()     --> embed.shutdown()  (退出事件循环 + 杀 pi 子进程)
//!
//! 状态机 (spec: Sidebar session item display) 由 **AgentService** 从
//! `drain` 首批字节 / `alive()` 观测推导 (Starting → Running → Exited);
//! 最后一帧保留发生在 AgentTerminal 的本地 parser (task 3.4/3.5)。
//!
//! change agent-service task 3.5: 本文件自 GUI 迁入 agent-service,
//! `AgentEntity` trait impl 已溶解为 inherent 方法 (SessionIo 走同名转发)。
//! 与原 PTY 实现的对照关系见 design D6: 输入从字节改为结构化
//! KeyEvent / 文本。

use std::path::PathBuf;

use pi_shell_rs::app::embed::{EmbedConfig, EmbeddedApp};
use pi_shell_rs::app::theme::TuiTheme;


/// 终端网格回退尺寸 (首帧测量前使用; 自适应后由 pane 测量接管 —
/// 见 change `add-adaptive-terminal-grid` design D6)。与 pane.rs 渲染一致。
const COLS: u16 = 100;
const ROWS: u16 = 30;

/// change agent-service task 3.5 (design D2): 渲染面已整体溶解 —
/// name/root 元数据归 AgentService 注册表, vt100 parser/screen 归
/// AgentTerminal 本地, 状态三态由服务从 drain/alive 观测。本体只剩
/// embed 句柄 + 尺寸去重缓存。
pub struct PiAgentShell {
    /// 嵌入会话句柄 (输入注入 / 取帧 / 关闭)
    embed: EmbeddedApp,
    /// 当前网格尺寸 (cols, rows): embed 侧去重依据; 初始为回退常量 (D6)
    grid_size: (u16, u16),
}

impl PiAgentShell {
    /// 创建嵌入会话并在 `cwd` (workspace 路径) 下启动 pi。
    ///
    /// `name` 是 sidebar 显示的名字 (由 app 层负责分配)。
    /// `theme` 是宿主按当前主题构造的注入配色 (add-light-dark-theme D4:
    /// 颜色真相在宿主)。
    /// 失败 (pi 缺失/探活超时) 返回 Err, 不会留下半开的会话。
    pub fn new(_name: String, cwd: PathBuf, theme: TuiTheme) -> Result<Self, String> {
        Self::spawn(cwd, None, theme)
    }

    /// 测试专用: 以指定 pi 二进制 (stub) 构造会话 (配色用默认值)。
    /// 测试专用: 以指定 pi 二进制 (stub) 构造会话 — 跨 crate 测试工厂
    /// (GUI cfg(test)) 消费, 生产路径用 `new` (task 3.5 迁移注记)。
    #[allow(dead_code)] // 仅测试构建的 GUI 工厂调用
    pub fn new_with_pi_bin(
        _name: String,
        cwd: PathBuf,
        pi_bin: Option<String>,
    ) -> Result<Self, String> {
        Self::spawn(cwd, pi_bin, TuiTheme::default())
    }

    /// 以指定 pi 二进制启动会话 (生产走 `None` = PATH 解析; 测试注入 stub)。
    ///
    /// 输入: cwd — 工作目录 (spec: Session working directory); pi_bin — pi
    ///       可执行文件 (None = Windows PATHEXT 解析, 解析不到再回退
    ///       resolve_binary()); theme — 宿主注入配色 (add-light-dark-theme D4)
    /// 输出: 成功返回就绪 embed 会话; 失败 (pi 缺失/探活超时) 返回 Err,
    ///       不留下半开会话
    fn spawn(cwd: PathBuf, pi_bin: Option<String>, theme: TuiTheme) -> Result<Self, String> {
        let config = EmbedConfig {
            // 测试注入的 pi_bin 优先; 否则 Windows 上做 PATHEXT 语义解析
            // (见 resolve_pi_bin), 解析不到再回退 None = resolve_binary()
            pi_bin: pi_bin.or_else(resolve_pi_bin),
            pi_args: Vec::new(),
            cwd: Some(cwd.clone()),
            cols: COLS,
            rows: ROWS,
            // 标题/剪贴板: GUI 尚未接线 (见 change 跟进项)。显式 no-op,
            // 避免缺省 sink 把 SetTitle/OSC52 转义序列写进 GUI 进程的 stdout。
            set_title: Some(Box::new(|_t: String| {})),
            copy_text: Some(Box::new(|_t: String| {})),
            // 宿主配色注入 (add-light-dark-theme D4)
            theme: Some(theme),
        };
        let embed = EmbeddedApp::spawn(config)?;

        Ok(Self {
            embed,
            grid_size: (COLS, ROWS),
        })
    }
}

/// Windows 上解析 pi 可执行文件; 其他平台恒 `None` (维持原样: 走
/// `resolve_binary()` 的 `PI_BIN` 或 PATH 上的 `pi`)。
///
/// 为什么需要: `Command::new("pi")` 走 CreateProcess, 只尝试 `pi.exe`,
/// 既不读 PATHEXT, 也不执行安装器放的无扩展名 sh 脚本 `bin\pi` /
/// `bin\pi.cmd` — 报 `failed to spawn \`pi --mode rpc\`: program not found`
/// (cargo run 实测)。而 `pi.cmd` 可被直接 spawn (CreateProcess 对
/// .cmd 内部转 cmd.exe, 实测 RPC 握手通过)。
///
/// 解析顺序: `PI_BIN` 显式覆盖 → PATH 上逐目录按 pi.exe → pi.cmd →
/// pi.bat 找 (cmd 的 PATHEXT 语义, 目录优先)。找不到返回 None,
/// 保留原有 "pi" 报错路径, 不吞掉真正的缺装信息。
#[cfg(windows)]
fn resolve_pi_bin() -> Option<String> {
    resolve_pi_bin_in(std::env::var("PI_BIN").ok(), std::env::var_os("PATH"))
}

/// [`resolve_pi_bin`] 的纯函数核心 (注入 env, 便于测试不改进程环境)。
#[cfg(windows)]
fn resolve_pi_bin_in(pi_bin: Option<String>, path: Option<std::ffi::OsString>) -> Option<String> {
    if let Some(bin) = pi_bin {
        if !bin.is_empty() {
            return Some(bin);
        }
    }
    let path = path?;
    for dir in std::env::split_paths(&path) {
        for ext in ["exe", "cmd", "bat"] {
            let cand = dir.join(format!("pi.{ext}"));
            if cand.is_file() {
                return Some(cand.to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// 非 Windows: 不做解析, 交回 pi-shell-rs 的 `resolve_binary()`。
#[cfg(not(windows))]
fn resolve_pi_bin() -> Option<String> {
    None
}

impl PiAgentShell {
    fn send_key(&mut self, key: crossterm::event::KeyEvent) {
        self.embed.inject_key(key);
    }

    fn send_text(&mut self, text: &str) {
        self.embed.inject_text(text);
    }

    fn send_wheel(&mut self, lines: i16) {
        self.embed.inject_wheel(lines);
    }

    fn send_click(&mut self, x: u16, y: u16) {
        self.embed.inject_click(x, y);
    }

    fn shutdown(&mut self) {
        // 退出事件循环并 join (线程侧杀 pi 子进程, spec: Manual session close)
        // 存活性由 embed.is_running 观测 (服务侧 alive → Exited 三态)
        self.embed.shutdown();
    }

    fn resize(&mut self, cols: u16, rows: u16) -> bool {
        // Exited: embed 线程已死 (spec: Grid resize propagation — exited
        // 会话不 reflow; 屏幕保留的半边归 AgentTerminal 本地 parser)
        if !self.embed.is_running() {
            return false;
        }
        let (cols, rows) = (cols.max(1), rows.max(1));
        // 同尺寸去重: 拖动窗口时每个 distinct size 只传播一次
        if self.grid_size == (cols, rows) {
            return false;
        }
        self.grid_size = (cols, rows);
        // embed TUI 下一帧 autoresize 重绘 (vt100 半边由 AgentTerminal
        // 的本地 parser 同拍 set_size — task 3.4)
        self.embed.resize(cols, rows);
        true
    }
    fn set_theme(&mut self, theme: TuiTheme) {
        // 转发给 embed: UiEvent::Theme → 事件循环应用 + 重绘 (D4)
        self.embed.set_theme(theme);
    }
}

/// change agent-service task 3.2: 服务侧控制面（design D2）。
///
/// - `drain` = 原始 ANSI 字节**所有权移动**（不喂本体 parser —— 渲染
///   parser 已归 AgentTerminal，双喂会分账；embed_layout 测试仍直调
///   `poll()` 自喂自读，不经服务）；
/// - `alive` 直读 embed 线程存活（不依赖 `status` 字段 —— 那由 `poll()`
///   维护，而服务路径不再调它）。
impl crate::session::SessionIo for PiAgentShell {
    fn drain(&mut self) -> Vec<u8> {
        self.embed.take_ansi()
    }

    fn alive(&self) -> bool {
        self.embed.is_running()
    }

    fn send_key(&mut self, key: crossterm::event::KeyEvent) {
        PiAgentShell::send_key(self, key);
    }

    fn send_text(&mut self, text: &str) {
        PiAgentShell::send_text(self, text);
    }

    fn send_wheel(&mut self, lines: i16) {
        PiAgentShell::send_wheel(self, lines);
    }

    fn send_click(&mut self, x: u16, y: u16) {
        PiAgentShell::send_click(self, x, y);
    }

    fn resize(&mut self, cols: u16, rows: u16) -> bool {
        PiAgentShell::resize(self, cols, rows)
    }

    fn set_theme(&mut self, theme: &TuiTheme) {
        PiAgentShell::set_theme(self, theme.clone());
    }

    fn shutdown(&mut self) {
        PiAgentShell::shutdown(self);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
// add-core-logging 3.3: 测试豁免 — 跳过说明/探针输出是测试行为
#[allow(clippy::print_stdout, clippy::print_stderr)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// task 1.1 spike: 会话整体必须 Send+Sync (所有权进 `Service: Send + Sync`);
    /// 与 agent-service crate 内 `EmbeddedApp` 断言互补 (构造件 + 包装体)。
    #[test]
    fn pi_agent_shell_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<PiAgentShell>();
    }

    /// 按需编译共享假 pi 夹具（change fix-windows-test-baseline D1，与
    /// `src/app.rs` / `tests/embed_layout.rs` 的同名助手保持同步）：
    /// rustc 出到 temp 缓存（源 mtime 键），唯一名临时 + rename 防互踩。
    fn ensure_fake_pi(variant: &str) -> PathBuf {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests")
            .join("fixtures")
            .join("fake_pi.rs");
        let mtime = std::fs::metadata(&src)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let exe = if cfg!(windows) { ".exe" } else { "" };
        let out = std::env::temp_dir().join(format!("balabala-fake-pi{variant}-{mtime}{exe}"));
        if out.exists() {
            return out;
        }
        // 串行化编译：并行首跑各起一个 rustc 会把冷路径拖过测试等待预算
        // （实测4并发 → 会话创建超时）；等锁期间赢家建好则直接用。
        static COMPILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = COMPILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if out.exists() {
            return out;
        }
        let seq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = std::env::temp_dir().join(format!(
            "balabala-fake-pi{variant}-{mtime}-{}-{seq}.tmp{exe}",
            std::process::id()
        ));
        let st = std::process::Command::new("rustc")
            .arg("--edition")
            .arg("2021")
            .arg(&src)
            .arg("-o")
            .arg(&tmp)
            .status()
            .expect("rustc 应在 PATH（与 cargo 同工具链）");
        assert!(st.success(), "rustc 编译假 pi 应成功: {src:?}");
        let _ = std::fs::remove_file(tmp.with_extension("pdb")); // 孤儿调试符号不进 temp
        match std::fs::rename(&tmp, &out) {
            Ok(_) => out,
            Err(_) if out.exists() => {
                let _ = std::fs::remove_file(&tmp); // 输家用赢家的完整文件
                out
            }
            Err(_) => tmp, // 极端: 目标不可替换 → 用自己的
        }
    }

    /// 假 pi: 记录 cwd 并对每个 JSON 请求回 success
    /// (与 tests/embed_layout.rs 同款, 探活/事件循环可跑通; 改用共享
    /// Rust 夹具 —— Win32 不能 spawn .sh)。
    fn write_stub(_dir: &std::path::Path) -> PathBuf {
        ensure_fake_pi("")
    }

    /// Windows: 解析必须给出可直接 spawn 的文件, 否则
    /// `Command::new("pi")` 报 program not found (cargo run 实测回归)。
    #[cfg(windows)]
    #[test]
    fn resolve_pi_bin_resolves_to_existing_executable() {
        // PI_BIN 显式覆盖优先 (同一分支)
        assert_eq!(
            resolve_pi_bin_in(
                Some(r"C:\does\not\exist\pi.exe".into()),
                Some(std::ffi::OsString::from("C:\\nowhere")),
            )
            .as_deref(),
            Some(r"C:\does\not\exist\pi.exe"),
            "PI_BIN 显式覆盖必须优先"
        );

        // 空 PI_BIN 视为未设置 (不 spawn "" )
        assert!(
            resolve_pi_bin_in(
                Some(String::new()),
                Some(std::ffi::OsString::from("C:\\nowhere"))
            )
            .is_none(),
            "空 PI_BIN 必须跳过"
        );

        // PATH 解析 (若装了 pi): 结果必须是已存在的文件且带可执行后缀
        if let Some(bin) = resolve_pi_bin() {
            assert!(
                std::path::Path::new(&bin).is_file(),
                "解析结果必须存在: {bin}"
            );
            let lower = bin.to_ascii_lowercase();
            assert!(
                lower.ends_with(".exe") || lower.ends_with(".cmd") || lower.ends_with(".bat"),
                "必须带 Windows 可执行后缀: {bin}"
            );
        }
    }

    /// 端到端: 生产路径 (pi_bin=None) 必须解析到可 spawn 的 pi 并完成探活
    /// — 即 `cargo run` 报 `program not found` 的回归测试。未装 pi 则跳过。
    #[test]
    fn production_spawn_resolves_real_pi() {
        if resolve_pi_bin().is_none() && std::env::var("PI_BIN").is_err() {
            eprintln!("pi 不在 PATH 上, 跳过");
            return;
        }
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pi-real-{unique}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();

        // 真实生产入口 (None -> resolve_pi_bin -> pi --mode rpc 探活)
        let shell = PiAgentShell::new("pi-real".into(), dir.clone(), TuiTheme::default())
            .expect("生产路径必须能启动 pi (Windows: 不得报 program not found)");
        shell_embed_running(&shell);

        let _ = fs::remove_dir_all(&dir);
    }

    /// embed 句柄存活断言 (探活成功 = 子进程已拉起)
    fn shell_embed_running(shell: &PiAgentShell) {
        assert!(shell.embed.is_running(), "pi 子进程必须存活");
    }

    /// spec: Grid resize propagation 的 embed 半边 — 去重 + Exited 不传播;
    /// vt100 屏幕 reflow / 逐字节保留的半边归 AgentTerminal 本地 parser
    /// (design D2 渲染面溶解, 见 pane `apply_grid_size` 测试)。
    #[test]
    fn resize_dedupes_and_shutdown_stops_propagation() {
        let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("pi-shell-resize-{unique}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let stub = write_stub(&dir);

        let mut shell = PiAgentShell::new_with_pi_bin(
            "pi-t".into(),
            dir.clone(),
            Some(stub.to_str().unwrap().to_string()),
        )
        .expect("stub embed spawn");

        // 首帧测量前 = 回退常量
        assert_eq!(shell.grid_size, (COLS, ROWS));

        // 尺寸变化必须传播 + 记录
        assert!(shell.resize(80, 24), "尺寸变化必须传播");
        assert_eq!(shell.grid_size, (80, 24));

        // 去重: 同尺寸不再传播 (spec: Unchanged layout propagates nothing)
        assert!(!shell.resize(80, 24), "同尺寸必须去重");

        // Exited: 不传播 (spec: Exited session screen preserved 的 embed 半边)
        shell.shutdown();
        assert!(!shell.embed.is_running(), "shutdown 后 embed 线程必须退出");
        assert!(!shell.resize(60, 20), "Exited 会话不得 resize");
        assert_eq!(shell.grid_size, (80, 24), "Exited 不得更新尺寸状态");

        let _ = fs::remove_dir_all(&dir);
    }
}