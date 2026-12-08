//! gpui 入口: 只负责开窗口, 真正的逻辑在 `app.rs`。
//!
//! UI 栈为 gpui-kit (change: port-ui-to-gpui-kit); 迁移前的旧 UI
//! 实现已随本 change 移除 (见 git history)。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
// 门控在模块文件内 (#![cfg(debug_assertions)]): release 下模块为空壳,
// 注册表/section 代码不进二进制 (design D5)
mod debug;

mod menu;
mod center; // 签族注册表 + 中槽面板 (D11/D8, task 3.1 起)
mod host; // 宿主能力区 (D25 第四区, task 2.10 成形)
mod project_model;
// 直起运行时 + 服务登记件 (change retire-router-vml 3.1, design D3/D4)
mod actor_runtime;
mod service_registry;
mod service_layer;
// 每域 Entity 薄壳 (introduce-view-model-layer task 1.5, design D4a):
// 机制与隔离通知测试就位; 状态迁壳随 4.x (见模块文档, 裁示 B)
mod domain_handles; // 构造期域句柄 (spec R2 注入口)
mod domain_shells;
mod settings;
mod solution_config;
// 日志查看器 (add-core-logging): 非门控 — release 常驻 (B 方案)
mod log_viewer;
// console 容器面板 (embed-gpui-agent-terminal task 2.4, design D5)
mod console_surface;
mod shell;
mod theme_preference;
// 签账本域 (change retire-router-vml 3.4 归位, 原 vml domains/tabs.rs)
mod tabs_vm;
// VM 生命周期 spec 无头钉 (retire-router-vml 3.4 自 vml tests 迁入)
#[cfg(test)]
mod vm_lifecycle_tests;
mod test_kit; // 共享测试样板 (task 4.2, cfg(test))
mod workspace;
// 启动关卡 (launcher-startup): 启动阶段唯一窗口, 先于主窗
mod launcher;

fn main() {
    // 核心日志组件第一行接管 (add-core-logging spec: Logging initializes
    // before any other subsystem): JSONL + ring + 权威过滤就位, 此后一切
    // 输出经分级宏。失败不阻断启动 (降级无文件)。
    logging::init();

    // Windows GUI 子系统下 (release, 无控制台) crossterm 的 ANSI 支持探测修复:
    // `supports_ansi()` 先试 enable_vt_processing (需有效控制台句柄, GUI 进程必败),
    // 失败则回退看 TERM != "dumb"。Windows 默认不设 TERM → 返回 false →
    // crossterm queue() 改走 execute_winapi() 直连控制台句柄 → Os 6 (handle
    // invalid) → pi-shell-rs embed 事件线程首帧 draw 即退 → 会话秒退、pi 子进程
    // 被杀 (实测: release 弹控制台窗口后立即结束; debug 是控制台子系统故不触发)。
    // 必须在任何 crossterm queue 调用前 (supports_ansi 的 Once 初始化前) 设置。
    #[cfg(windows)]
    unsafe {
        if std::env::var_os("TERM").is_none() {
            std::env::set_var("TERM", "xterm-256color");
        }
    }

    gpui_kit::application()
        // 图标资产 (tab 关闭 × 等 SVG): gpui 的默认 AssetSource 是 `()`,
        // 不挂 gpui_kit::assets::Assets 则所有 svg 加载失败 (空白按钮, 2026-11-10
        // headed 验收实测)
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
        gpui_kit::init(cx);
        // 关窗即退: gpui 的 Default 在 macOS 上是 Explicit (实测关窗
        // 进程残留); LastWindowClosed 与 eframe 原行为一致, 否则
        // drain 循环与 pty 子进程会随僵尸进程残留。
        cx.set_quit_mode(gpui_kit::QuitMode::LastWindowClosed);
        // 主题偏好 (add-theme-preference design D3): init 后立即读全局
        // 偏好并 apply, 先于 Launcher 打开 —— 钉住态首帧即生效 (顺带修
        // 旧缺口: gpui-component init 强制 Light, 此前要到主窗
        // TerminalApp::new 才 sync, 深色系统先见浅色 Launcher)。
        let theme_pref = crate::theme_preference::load_at(
            &crate::theme_preference::default_path(),
        );
        crate::theme_preference::apply_theme_preference(theme_pref, None, cx);

        // 启动关卡 (launcher-startup, design D1): 只出 Launcher。主窗在
        // 用户选定 workspace 后才由 Launcher 交棒打开 — 自动恢复已退场。
        launcher::open(cx);
    });
}
