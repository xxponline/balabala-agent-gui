//! task 3.1/3.2/3.3 view 测试：内容渲染（读域快照、零读盘）、只读、
//! md 双态切换、Dirty chrome（仅[重载]、恒一格、点击重载生效）。
//!
//! 驱动形态（cpp `panel_tests` 同款）：面板作根开窗 + 真
//! `DetailDomain`（file-subsystem 真 actor）—— 全链路与生产同轨。

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Focusable, Pixels, Point, ScrollDelta,
    TestAppContext, WindowBounds, WindowOptions, point, px, size,
};

use super::md::{MdView, ToggleMdView, ViewMode};
use super::missive::MissiveChainView;
use super::text::PureTextView;
use crate::testkit::{
    TempWorkspace, complete_missive, create_missive, create_typed_missive, insert_raw_missive,
};
use crate::vm::{DetailDomain, EntryState, ObjectKey};
use file_subsystem::contract::FileChanged;
use file_subsystem::contract::FileEvent;
use file_subsystem::service::FileServiceAdapter;
use missive_subsystem::contract::MissiveType;
use missive_subsystem::service::MissiveServiceAdapter;

/// 唯一临时文件（Drop 清理）。
struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str, ext: &str, content: &str) -> Self {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "detailview-{name}-{}-{}.{ext}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::write(&path, content).expect("write temp file");
        Self(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// 真域（file-subsystem 真 actor；测试静态 runtime —— GUI 主线程不在
/// tokio 上下文，asset `vm_runtime` 同款惰性自持）。
fn test_detail() -> DetailDomain {
    static RT: OnceLock<app_core::tokio::runtime::Runtime> = OnceLock::new();
    let rt = RT.get_or_init(|| {
        app_core::tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("detail-view-test")
            .build()
            .expect("detail view test runtime")
    });
    let svc = file_subsystem::spawn_service(rt.handle(), || {}).expect("spawn file-subsystem");
    DetailDomain::spawn(
        Some(Arc::new(FileServiceAdapter(svc))),
        None,
        crate::vm::inert_answer_port(),
    )
}

/// 三链成员 id（head → mid → tail；mid = 中间开签点）。
#[derive(Clone, Copy)]
struct ChainIds {
    head: i64,
    mid: i64,
}

/// 链测试静态 runtime（fixture 与真记录口共用）。
fn chain_rt() -> &'static app_core::tokio::runtime::Runtime {
    static RT: OnceLock<app_core::tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        app_core::tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("detail-chain-view-test")
            .build()
            .expect("detail chain view test runtime")
    })
}

/// 真域 + 已绑书信服务 + 三链（A(PhaseDone) → B(PhaseDone) → C(new)）。
/// 返回 `TempWorkspace` 由调用方保活（服务句柄与库目录随它）；同步测试
/// 经 `block_on` 建链（测试线程不在 tokio 内）。
fn test_detail_chain() -> (DetailDomain, TempWorkspace, ChainIds) {
    test_detail_chain_with_port(crate::vm::inert_answer_port())
}

/// 同三链，回答口由调用方给（add-agent-ask-tool 4.x 分发/单飞/成败断言）。
fn test_detail_chain_with_port(
    port: Arc<dyn crate::vm::AnswerPort>,
) -> (DetailDomain, TempWorkspace, ChainIds) {
    let rt = chain_rt();
    let (ws, ids) = rt.block_on(async {
        let ws = TempWorkspace::new(rt.handle()).await;
        let head = create_missive(&ws.svc, None, "链头标题").await;
        complete_missive(&ws.svc, head).await;
        let mid = create_missive(&ws.svc, Some(head), "中段标题").await;
        complete_missive(&ws.svc, mid).await;
        // 尾节点（new）—— 只进链，id 不需断言（渲染侧按标题断言）
        create_missive(&ws.svc, Some(mid), "尾段标题").await;
        (ws, ChainIds { head, mid })
    });
    let detail = DetailDomain::spawn(
        None,
        Some(Arc::new(MissiveServiceAdapter(ws.svc.clone()))),
        port,
    );
    (detail, ws, ids)
}

/// 只有 PhaseDone 成员的链（无 `new` → 无回答框，spec: answered chain
/// has no answer box）。
fn test_detail_answered() -> (DetailDomain, TempWorkspace, i64) {
    let rt = chain_rt();
    let (ws, id) = rt.block_on(async {
        let ws = TempWorkspace::new(rt.handle()).await;
        let head = create_missive(&ws.svc, None, "已答问题").await;
        complete_missive(&ws.svc, head).await;
        (ws, head)
    });
    let detail = DetailDomain::spawn(
        None,
        Some(Arc::new(MissiveServiceAdapter(ws.svc.clone()))),
        crate::vm::inert_answer_port(),
    );
    (detail, ws, id)
}

/// 跨线程等待（VM/服务在真实线程 —— run_until_parked + 真睡轮询，
/// asset `wait_asset_state` 同款）。
fn wait_for(cx: &mut TestAppContext, mut cond: impl FnMut(&mut TestAppContext) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if cond(cx) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 等快照 entry 到某态。
fn wait_entry_state(
    cx: &mut TestAppContext,
    detail: &DetailDomain,
    path: &PathBuf,
    ok: impl Fn(&crate::vm::EntryState) -> bool,
) -> bool {
    let detail = detail.clone();
    let path = path.clone();
    wait_for(cx, move |_| {
        detail
            .snapshot()
            .and_then(|s| s.file_entry(&path).map(|e| e.state.clone()))
            .is_some_and(|s| ok(&s))
    })
}

/// 等快照 entry Ready（内容在位）。
fn wait_ready(cx: &mut TestAppContext, detail: &DetailDomain, path: &PathBuf) -> bool {
    wait_entry_state(cx, detail, path, |s| {
        matches!(s, crate::vm::EntryState::Ready)
    })
}

/// 渲染一帧并取全部文本（前置 notify: 首帧可能从未失效过 —— 不 notify
/// 则 refresh/draw 空转, texts 恒空）。
///
/// **注意**: `texts()` 只收**文本元素**的绘制记录 —— `Editor` 内容走
/// 输入引擎绘制, **不进 texts**（旧 tab_tests 用 `state.value()` 断言
/// 正是此故）; markdown `TextView` 与普通 div 文本在内。
fn render_texts<V: gpui::gpui_kit::Render>(
    handle: AnyWindowHandle,
    view: &Entity<V>,
    cx: &mut TestAppContext,
) -> Vec<String> {
    view.update(cx, |_, cx| cx.notify());
    // menu_tests 口径: render_frame → 刷一拍 → **再读** (记录发生在绘制,
    // 与读取分帧; 同帧即读会读到上一帧/空)。
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("render frame");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, _| {
        gpui::gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect()
    })
    .expect("read texts")
}

/// 以面板为根开窗。
fn open_text_panel(
    cx: &mut TestAppContext,
    path: PathBuf,
    detail: DetailDomain,
) -> (AnyWindowHandle, Entity<PureTextView>) {
    cx.update(gpui::gpui_kit::init);
    let (handle, view) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| {
                let detail: Arc<dyn app_core::contract::detail::DetailVm> = Arc::new(detail);
                cx.new(|cx| PureTextView::new(path, detail, window, cx))
            },
        )
        .expect("open text window")
    });
    // cpp open_panel 同款: 开窗后刷一拍 (首帧前置效果)
    cx.run_until_parked();
    (handle, view)
}

fn open_md_view(
    cx: &mut TestAppContext,
    path: PathBuf,
    detail: DetailDomain,
) -> (AnyWindowHandle, Entity<MdView>) {
    cx.update(gpui::gpui_kit::init);
    // standalone 面板无 宿主根实体 —— 切换键位自 bind (app.rs
    // platform_binding 同款载荷; context=None 任意 context 匹配)。
    cx.update(|cx| {
        let binding = gpui::gpui_kit::KeyBinding::load(
            "secondary-shift-m",
            Box::new(ToggleMdView),
            None,
            false,
            None,
            cx,
        )
        .expect("键位串合法");
        cx.bind_keys([binding]);
    });
    let (handle, view) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| {
                let detail: Arc<dyn app_core::contract::detail::DetailVm> = Arc::new(detail);
                cx.new(|cx| MdView::new(path, detail, window, cx))
            },
        )
        .expect("open md window")
    });
    cx.run_until_parked();
    (handle, view)
}

// ================= task 3.1: text viewer =================

/// 内容经域快照渲染 + 只读双保险 + cursor 0 + 无保存口
/// （spec: content from domain / read-only / opens at file start）。
#[gpui::gpui_kit::test]
fn text_viewer_renders_domain_content_readonly(cx: &mut TestAppContext) {
    let f = TempFile::new("render", "rs", "fn view31_probe() { let n = 1; }");
    let detail = test_detail();
    // 真实次序: 先开签（面板构造）→ 内容落地
    let (handle, view) = open_text_panel(cx, f.0.clone(), detail.clone());
    // 构造期零读盘: editor 空 buffer（内容未达）
    let early = cx.update(|cx| view.read(cx).state.read(cx).value().to_string());
    assert!(
        !early.contains("view31_probe"),
        "构造期不得有内容（零读盘）: {early:?}"
    );
    // 域侧开签（队列无人排水也无妨 —— entry 照落）
    detail.open(f.0.clone());
    assert!(wait_ready(cx, &detail, &f.0), "entry 必须达 Ready");
    let _ = render_texts(handle, &view, cx); // 触帧（内容走 state.value 断言）

    // 读口断言（tab_tests 同款缝; Editor 内容不经 texts —— 见 render_texts 注）
    let (value, editable, lang, cursor, title) = cx.update(|cx| {
        let panel = view.read(cx);
        let state = panel.state.read(cx);
        (
            state.value().to_string(),
            state.is_editable(),
            state.language_name(),
            state.cursor(),
            panel.title.clone(),
        )
    });
    assert!(
        value.contains("fn view31_probe()"),
        "内容经域快照灌入 editor: {value:?}"
    );
    assert_eq!(
        cursor, 0,
        "打开即文件开头 (replace_all 承接 default_value 语义)"
    );
    assert!(
        value.contains("fn view31_probe()"),
        "editor 灌入: {value:?}"
    );
    assert!(!editable, "状态侧 readonly 双保险");
    assert_eq!(lang, "rust", "language 生效");
    assert_eq!(
        title.as_ref(),
        f.0.file_name().unwrap().to_string_lossy(),
        "标题 = 文件名"
    );

    // 键入不得改变 buffer（spec: viewer is read-only）
    let focus = cx.update(|cx| view.read(cx).focus_handle(cx));
    cx.update_window(handle, |_, window, cx| {
        focus.clone().focus(window, cx);
    })
    .expect("focus");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let mut scope = window.within("viewer-pane");
        scope.input("HACKED", cx);
    })
    .expect("input");
    cx.run_until_parked();
    let after = cx.update(|cx| view.read(cx).state.read(cx).value().to_string());
    assert_eq!(after, value, "只读: 键入后内容不变");

    // 无保存口（spec: no save affordance）
    let texts = render_texts(handle, &view, cx);
    assert!(
        !texts
            .iter()
            .any(|t| t.contains("save") || t.contains("保存") || t.contains("Save")),
        "不得有保存控件: {texts:?}"
    );
}

/// 读失败 → 错误页点名原因（spec: Failed 错误态，绝不伪装空内容）。
#[gpui::gpui_kit::test]
fn text_viewer_shows_error_page_on_failed_reload(cx: &mut TestAppContext) {
    let f = TempFile::new("fail", "rs", "fn ok() {}");
    let detail = test_detail();
    let (handle, view) = open_text_panel(cx, f.0.clone(), detail.clone());
    detail.open(f.0.clone());
    assert!(wait_ready(cx, &detail, &f.0), "先 Ready");

    std::fs::remove_file(&f.0).expect("delete");
    detail.reload(f.0.clone());
    assert!(
        wait_entry_state(cx, &detail, &f.0, |s| matches!(
            s,
            crate::vm::EntryState::Failed { .. }
        )),
        "重载失败必须落 Failed"
    );
    let texts = render_texts(handle, &view, cx);
    assert!(
        texts
            .iter()
            .any(|t| t.contains("无法显示文件") && t.contains("file not found")),
        "错误页点名原因: {texts:?}"
    );
    let _ = view;
}

// ================= task 3.2: md viewer =================

/// 默认渲染态 + 渲染内容在场 + 切换就地（双态实体不重建）。
#[gpui::gpui_kit::test]
fn md_viewer_renders_and_toggles_in_place(cx: &mut TestAppContext) {
    let f = TempFile::new("md", "md", "# HelloMdView\n\nplain body line\n");
    let detail = test_detail();
    let (handle, view) = open_md_view(cx, f.0.clone(), detail.clone());
    detail.open(f.0.clone());
    assert!(wait_ready(cx, &detail, &f.0), "entry Ready");

    // 默认渲染态（spec: opens in rendered mode）
    let mode = cx.update(|cx| view.read(cx).view_mode);
    assert_eq!(mode, ViewMode::Rendered);
    let texts = render_texts(handle, &view, cx);
    assert!(
        texts.iter().any(|t| t.contains("plain body line")),
        "渲染内容在场: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("# HelloMdView")),
        "渲染态不显原始标记: {texts:?}"
    );
    let (md_id, editor_id) = cx.update(|cx| {
        let p = view.read(cx);
        (p.md_state.entity_id(), p.editor.entity_id())
    });

    // 切换: 走 action（spec: Markdown view toggle; 聚焦面板后按键 ——
    // 与旧 tab_tests 的 action 路径同 body; title_suffix 按钮由 dock
    // 标题栏渲染, standalone 帧内不存在, 由 title_suffix 直读断言）。
    let has_suffix = cx
        .update_window(handle, |_, window, cx| {
            view.update(cx, |p, cx| {
                gpui::gpui_kit::component::dock::Panel::title_suffix(p, window, cx).is_some()
            })
        })
        .expect("title_suffix");
    assert!(has_suffix, "md 面板提供切换钮 (spec: toggle present)");
    let focus = cx.update(|cx| view.read(cx).focus_handle(cx));
    cx.update_window(handle, |_, window, cx| {
        focus.clone().focus(window, cx);
    })
    .expect("focus");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let mut scope = window.within("md-pane");
        scope.press("secondary-shift-m", cx);
    })
    .expect("press");
    cx.run_until_parked();
    let mode = cx.update(|cx| view.read(cx).view_mode);
    assert_eq!(mode, ViewMode::Source, "action 切到源码");
    let (md_id2, editor_id2) = cx.update(|cx| {
        let p = view.read(cx);
        (p.md_state.entity_id(), p.editor.entity_id())
    });
    assert_eq!(md_id, md_id2, "切换不重建 Rendered 态 (D3)");
    assert_eq!(editor_id, editor_id2, "切换不重建 Source 态 (D3)");
    // 源码态 = Editor: 内容/光标走 state 读口 (texts() 不收 Editor)
    let (src_value, cursor) = cx.update(|cx| {
        let e = view.read(cx).editor.read(cx);
        (e.value().to_string(), e.cursor())
    });
    assert!(
        src_value.contains("# HelloMdView"),
        "源码态显原始 markdown: {src_value:?}"
    );
    assert_eq!(cursor, 0, "源码态首行在顶");

    // 切回渲染 (action 再按): Source 态焦点 = editor handle —— 重聚焦后
    // 按键才落在 md-source-pane 的观测焦点上。
    let focus_src = cx.update(|cx| view.read(cx).focus_handle(cx));
    cx.update_window(handle, |_, window, cx| {
        focus_src.clone().focus(window, cx);
    })
    .expect("focus source");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let mut scope = window.within("md-source-pane");
        scope.press("secondary-shift-m", cx);
    })
    .expect("press back");
    cx.run_until_parked();
    let mode = cx.update(|cx| view.read(cx).view_mode);
    assert_eq!(mode, ViewMode::Rendered, "action 切回渲染");
}

/// 重开（新面板实体）模式复位 Rendered（spec: Reopen resets to
/// rendered —— 模式不持久）。
#[gpui::gpui_kit::test]
fn md_new_panel_starts_rendered(cx: &mut TestAppContext) {
    let f = TempFile::new("md-reopen", "md", "# again\n");
    let detail = test_detail();
    let (handle, view) = open_md_view(cx, f.0.clone(), detail.clone());
    detail.open(f.0.clone());
    assert!(wait_ready(cx, &detail, &f.0), "entry Ready");
    // 切到源码 (action)
    let focus = cx.update(|cx| view.read(cx).focus_handle(cx));
    cx.update_window(handle, |_, window, cx| {
        focus.clone().focus(window, cx);
    })
    .expect("focus");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let mut scope = window.within("md-pane");
        scope.press("secondary-shift-m", cx);
    })
    .expect("press");
    cx.run_until_parked();
    let mode = cx.update(|cx| view.read(cx).view_mode);
    assert_eq!(mode, ViewMode::Source);
    // 拆旧开新（dedup 关签重开的面板级等价）→ 复位 Rendered
    drop(view);
    let (_handle2, view2) = open_md_view(cx, f.0.clone(), detail.clone());
    let mode = cx.update(|cx| view2.read(cx).view_mode);
    assert_eq!(mode, ViewMode::Rendered, "重开复位渲染态");
}

// ================= task 3.3: Dirty chrome =================

/// 变更 → Dirty chrome（仅[重载]、无忽略）；重复变更恒一格；
/// 点 [重载] → 新内容 + chrome 消（spec 场景逐条）。
#[gpui::gpui_kit::test]
fn dirty_chrome_lights_then_reload_clears(cx: &mut TestAppContext) {
    let f = TempFile::new("chrome", "rs", "fn v1() {}\n");
    let detail = test_detail();
    let (handle, view) = open_text_panel(cx, f.0.clone(), detail.clone());
    detail.open(f.0.clone());
    assert!(wait_ready(cx, &detail, &f.0), "entry Ready");

    // 就绪帧: 无 chrome
    let texts = render_texts(handle, &view, cx);
    assert!(
        !texts.iter().any(|t| t.contains("文件已在磁盘上改变")),
        "Ready 不得有 chrome: {texts:?}"
    );

    // 磁盘改动 + 变更推送（VM 真链路: Ready → Dirty）
    std::fs::write(&f.0, "fn v2() {}\n").expect("edit");
    let v_before = detail.version();
    detail.inject(FileEvent::FileChanged(FileChanged { path: f.0.clone() }));
    assert!(
        wait_entry_state(cx, &detail, &f.0, |s| matches!(
            s,
            crate::vm::EntryState::Dirty
        )),
        "必须落 Dirty"
    );
    // 唤醒拍后 chrome 在场
    cx.executor().advance_clock(Duration::from_millis(60));
    cx.run_until_parked();
    let texts = render_texts(handle, &view, cx);
    assert!(
        texts.iter().any(|t| t.contains("文件已在磁盘上改变")),
        "Dirty chrome 在场: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("[重载]")),
        "chrome 仅 [重载] 按钮: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("忽略")),
        "无忽略按钮 (决议 #7): {texts:?}"
    );
    let v_after_first = detail.version();
    assert_eq!(v_after_first, v_before + 1, "首次变更加一版");

    // 重复变更: 幂等 —— 不再 bump、chrome 恒一格
    detail.inject(FileEvent::FileChanged(FileChanged { path: f.0.clone() }));
    detail.inject(FileEvent::FileChanged(FileChanged { path: f.0.clone() }));
    cx.executor().advance_clock(Duration::from_millis(60));
    cx.run_until_parked();
    assert_eq!(
        detail.version(),
        v_after_first,
        "重复变更不 bump (Dirty 幂等)"
    );
    let texts = render_texts(handle, &view, cx);
    let bars = texts
        .iter()
        .filter(|t| t.contains("文件已在磁盘上改变"))
        .count();
    assert_eq!(bars, 1, "chrome 恒一格不叠: {texts:?}");

    // 点 [重载] → 新内容 + chrome 消
    cx.update_window(handle, |_, window, cx| window.click("detail-reload", cx))
        .expect("click reload");
    assert!(
        wait_entry_state(cx, &detail, &f.0, |s| matches!(
            s,
            crate::vm::EntryState::Ready
        )),
        "重载回 Ready"
    );
    cx.executor().advance_clock(Duration::from_millis(60));
    cx.run_until_parked();
    let texts = render_texts(handle, &view, cx);
    let value = cx.update(|cx| view.read(cx).state.read(cx).value().to_string());
    assert!(
        value.contains("fn v2()"),
        "重载后新内容经 editor: {value:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("文件已在磁盘上改变")),
        "chrome 消 (spec: clears on success): {texts:?}"
    );
    let _ = view;
}

/// Loading 态渲染进度页（纯核态直注 —— 快读难在集成里捕捉，这里钉
/// 渲染分支本身）。
#[gpui::gpui_kit::test]
fn loading_and_failed_render_pages(cx: &mut TestAppContext) {
    let f = TempFile::new("pages", "rs", "fn pages() {}\n");
    let detail = test_detail();
    let (handle, view) = open_text_panel(cx, f.0.clone(), detail.clone());
    // EXPERIMENT: 推进假时钟 (首帧可能挂定时器上)
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    // 未开签: entry 缺位 → 防御渲染走 Loading 页
    let texts = render_texts(handle, &view, cx);
    let loading_registered = cx
        .update_window(handle, |_, window, _| {
            window.try_find("detail-loading").is_some()
        })
        .expect("find");
    assert!(
        texts.iter().any(|t| t.contains("加载中")),
        "entry 缺位兜底 Loading 页: texts={texts:?} registered={loading_registered}"
    );
    // 开签 → Ready 内容页
    detail.open(f.0.clone());
    assert!(wait_ready(cx, &detail, &f.0), "Ready");
    // Ready = Editor 内容页: 先渲染一帧 (sync_content 在 render 内灌入)
    // 再走 state 读口 (texts() 不收 Editor)
    let _ = render_texts(handle, &view, cx);
    let value = cx.update(|cx| view.read(cx).state.read(cx).value().to_string());
    assert!(
        value.contains("fn pages()"),
        "Ready 内容页经域快照灌入 editor: {value:?}"
    );
}

// ================= task 3.1/3.2: missive chain viewer =================

/// 以链面板为根开窗。
fn open_chain_panel(
    cx: &mut TestAppContext,
    anchor: i64,
    detail: DetailDomain,
) -> (AnyWindowHandle, Entity<MissiveChainView>) {
    cx.update(gpui::gpui_kit::init);
    let (handle, view) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| {
                let detail: Arc<dyn app_core::contract::detail::DetailVm> = Arc::new(detail);
                cx.new(|cx| MissiveChainView::new(anchor, detail, window, cx))
            },
        )
        .expect("open chain window")
    });
    cx.run_until_parked();
    (handle, view)
}

/// 等链 entry 到某态。
fn wait_chain_state(
    cx: &mut TestAppContext,
    detail: &DetailDomain,
    anchor: i64,
    ok: impl Fn(&EntryState) -> bool,
) -> bool {
    let detail = detail.clone();
    wait_for(cx, move |_| {
        detail
            .snapshot()
            .and_then(|s| {
                s.entries
                    .get(&ObjectKey::Missive(anchor))
                    .map(|e| e.state.clone())
            })
            .is_some_and(|s| ok(&s))
    })
}

/// entry 缺位 → 防御 Loading 页 + 占位标题（spec: loading state；
/// design D6 落地前占位 `书信 #<id>`）。
#[gpui::gpui_kit::test]
fn chain_viewer_renders_loading_page_without_entry(cx: &mut TestAppContext) {
    let detail = test_detail();
    let (handle, view) = open_chain_panel(cx, 42, detail);
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();

    let texts = render_texts(handle, &view, cx);
    assert!(
        texts.iter().any(|t| t.contains("加载中")),
        "entry 缺位兜底 Loading 页: {texts:?}"
    );
    let title = cx.update(|cx| view.read(cx).title.clone());
    assert_eq!(title.as_ref(), "书信 #42", "链未达占位标题");
}

/// 链全字段渲染（标题 / from→to / 状态 / 时间戳 / 正文）+ 只读
/// （键入不变、无保存口 —— spec: All viewers are read-only）。
#[gpui::gpui_kit::test]
fn chain_viewer_renders_whole_chain_fields_readonly(cx: &mut TestAppContext) {
    let (detail, _ws, ids) = test_detail_chain();
    let (handle, view) = open_chain_panel(cx, ids.mid, detail.clone());
    detail.open_missive(ids.mid);
    assert!(
        wait_chain_state(cx, &detail, ids.mid, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );

    let texts = render_texts(handle, &view, cx);
    // 三节点标题全在场（head → tail）
    for t in ["链头标题", "中段标题", "尾段标题"] {
        assert!(
            texts.iter().any(|x| x.contains(t)),
            "节点标题 {t} 在场: {texts:?}"
        );
    }
    // from → to
    assert!(
        texts
            .iter()
            .any(|x| x.contains("agent:agent-1 → user:user-1")),
        "from→to 在场: {texts:?}"
    );
    // 状态（两面混态：mid = PhaseDone、tail = new）
    assert!(
        texts.iter().any(|x| x.contains("PhaseDone · 创建")),
        "历史面状态在场: {texts:?}"
    );
    assert!(
        texts.iter().any(|x| x.contains("new · 创建")),
        "行动面状态在场: {texts:?}"
    );
    // 时间戳
    assert!(
        texts
            .iter()
            .any(|x| x.contains("创建") && x.contains("更新")),
        "时间戳在场: {texts:?}"
    );
    // 正文
    assert!(
        texts.iter().any(|x| x.contains("中段标题 content")),
        "正文在场: {texts:?}"
    );
    // 无保存口（spec: no save affordance）
    assert!(
        !texts
            .iter()
            .any(|t| t.contains("保存") || t.contains("save") || t.contains("Save")),
        "不得有保存控件: {texts:?}"
    );

    // 键入不改快照（spec: typed characters SHALL NOT modify content）
    let before = render_texts(handle, &view, cx);
    let focus = cx.update(|cx| view.read(cx).focus_handle(cx));
    cx.update_window(handle, |_, window, cx| {
        focus.clone().focus(window, cx);
    })
    .expect("focus");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let mut scope = window.within("missive-chain-pane");
        scope.input("HACKED", cx);
    })
    .expect("input");
    cx.run_until_parked();
    let after = render_texts(handle, &view, cx);
    assert_eq!(after, before, "只读：键入后快照不变");
}

/// 造按序成链的体裁成员（prev 逐级相连；非末位成员落 PhaseDone 当
/// 后继前驱，末位保持 new）。返回 (域, 工作区保活, 成员 id 按序)。
fn typed_chain(members: &[(&str, MissiveType, &str)]) -> (DetailDomain, TempWorkspace, Vec<i64>) {
    typed_chain_with_port(members, crate::vm::inert_answer_port())
}

/// 同上，回答口由调用方给（3.3 表单单飞/成败断言）。
fn typed_chain_with_port(
    members: &[(&str, MissiveType, &str)],
    port: Arc<dyn crate::vm::AnswerPort>,
) -> (DetailDomain, TempWorkspace, Vec<i64>) {
    let rt = chain_rt();
    let (ws, ids) = rt.block_on(async {
        let ws = TempWorkspace::new(rt.handle()).await;
        let mut ids = Vec::new();
        let mut prev = None;
        let total = members.len();
        for (ix, (title, missive_type, content)) in members.iter().enumerate() {
            let id = create_typed_missive(&ws.svc, prev, title, *missive_type, content).await;
            ids.push(id);
            if ix + 1 < total {
                complete_missive(&ws.svc, id).await;
            }
            prev = Some(id);
        }
        (ws, ids)
    });
    let detail = DetailDomain::spawn(
        None,
        Some(Arc::new(MissiveServiceAdapter(ws.svc.clone()))),
        port,
    );
    (detail, ws, ids)
}

/// add-structured-ask-questions 3.1 / add-common-missive 1.4: 按体裁分派
/// 渲染分支 —— common 成员落 common 分支、合法 ask 成员落 ask 分支并渲染
/// 结构（spec: Chain members render through type-specific branches）。
#[gpui::gpui_kit::test]
fn chain_members_render_by_type_branch(cx: &mut TestAppContext) {
    let ask_content = r#"{"context":"共享背景","questions":[{"index":"1","title":"选哪个方案？","content":"正文 A"}]}"#;
    let (detail, _ws, ids) = typed_chain(&[
        ("老问题", MissiveType::Common, "老问题 content"),
        ("新问题", MissiveType::AskQuestions, ask_content),
    ]);
    let anchor = ids[1];
    let (handle, view) = open_chain_panel(cx, anchor, detail.clone());
    detail.open_missive(anchor);
    assert!(
        wait_chain_state(cx, &detail, anchor, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );

    let texts = render_texts(handle, &view, cx);
    let found = |cx: &mut TestAppContext, id: String| {
        cx.update_window(handle, move |_, window, _| window.try_find(id).is_some())
            .expect("read window")
    };
    assert!(
        found(cx, format!("missive-common-{}", ids[0])),
        "common 成员落 common 分支"
    );
    assert!(
        found(cx, format!("missive-ask-{}", ids[1])),
        "ask 成员落 ask 分支"
    );
    for t in ["共享背景", "[1] 选哪个方案？", "正文 A"] {
        assert!(
            texts.iter().any(|x| x.contains(t)),
            "ask 结构文本 {t} 在场: {texts:?}"
        );
    }
    assert!(
        texts.iter().any(|x| x.contains("老问题 content")),
        "common 正文按 md 在场: {texts:?}"
    );
}

/// change add-handoff-to-implement 6.1（spec: An unanswered handoff gets no
/// answer box / body falls to the common branch）：new handoff 链**无回答
/// 面**（无底部答案框、无表单），正文照常按 `common` 分支渲染。
#[gpui::gpui_kit::test]
fn unanswered_handoff_renders_body_without_an_answer_surface(cx: &mut TestAppContext) {
    let md = "# 交接任务\n\n- [ ] 第一步\n正文原样";
    let (detail, _ws, ids) = typed_chain(&[("交接任务", MissiveType::HandoffToImplement, md)]);
    let anchor = ids[0];
    let (handle, view) = open_chain_panel(cx, anchor, detail.clone());
    detail.open_missive(anchor);
    assert!(
        wait_chain_state(cx, &detail, anchor, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );

    let texts = render_texts(handle, &view, cx);
    for t in ["交接任务", "第一步", "正文原样"] {
        assert!(
            texts.iter().any(|x| x.contains(t)),
            "正文 {t} 照常渲染: {texts:?}"
        );
    }
    let (in_default, has_answer_box, has_form) = cx
        .update_window(handle, |_, window, _| {
            (
                window
                    .try_find(format!("missive-common-{anchor}"))
                    .is_some(),
                window.try_find("answer-box").is_some(),
                window
                    .try_find(format!("missive-ask-submit-{anchor}"))
                    .is_some(),
            )
        })
        .expect("read window");
    assert!(in_default, "正文落 common 渲染分支");
    assert!(!has_answer_box, "handoff 待答无底部答案框");
    assert!(!has_form, "handoff 待答无表单");
    assert!(
        !texts.iter().any(|x| x.contains("回答此问")),
        "链内无回答面文案: {texts:?}"
    );
}

/// add-structured-ask-questions 3.1 / add-common-missive 1.4: 解析失败的
/// ask 成员落 common 兜底（spec: Unparsable typed content falls back to the
/// common branch）。
#[gpui::gpui_kit::test]
fn unparsable_ask_content_falls_back_to_common_branch(cx: &mut TestAppContext) {
    // 服务创建面已按体裁校验（1.4）—— 坏载荷直插模拟存量/外部写入行。
    let (detail, ws, _ids) = typed_chain(&[]);
    let anchor = insert_raw_missive(
        &ws.dir,
        "坏问",
        MissiveType::AskQuestions,
        r#"{"questions":"不是数组"}"#,
    );
    let (handle, view) = open_chain_panel(cx, anchor, detail.clone());
    detail.open_missive(anchor);
    assert!(
        wait_chain_state(cx, &detail, anchor, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );

    let texts = render_texts(handle, &view, cx);
    let (in_ask, in_default) = cx
        .update_window(handle, |_, window, _| {
            (
                window.try_find(format!("missive-ask-{}", anchor)).is_some(),
                window
                    .try_find(format!("missive-common-{}", anchor))
                    .is_some(),
            )
        })
        .expect("read window");
    assert!(!in_ask, "不合 schema 不落 ask 分支");
    assert!(in_default, "落 common 兜底");
    assert!(
        texts.iter().any(|x| x.contains("不是数组")),
        "兜底面渲染原始 content: {texts:?}"
    );
}

/// add-structured-ask-questions 3.1: 成员间分割线 —— 首个成员前无、
/// 其余成员前各一条（spec: Chain members are visually separated）。
#[gpui::gpui_kit::test]
fn chain_members_are_visually_divided(cx: &mut TestAppContext) {
    let (detail, _ws, ids) = typed_chain(&[
        ("甲", MissiveType::Common, "甲 content"),
        ("乙", MissiveType::Common, "乙 content"),
        ("丙", MissiveType::Common, "丙 content"),
    ]);
    let anchor = ids[0];
    let (handle, view) = open_chain_panel(cx, anchor, detail.clone());
    detail.open_missive(anchor);
    assert!(
        wait_chain_state(cx, &detail, anchor, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );

    let _ = render_texts(handle, &view, cx);
    let divider = |cx: &mut TestAppContext, id: i64| {
        cx.update_window(handle, |_, window, _| {
            window.try_find(format!("missive-divider-{id}")).is_some()
        })
        .expect("read window")
    };
    assert!(!divider(cx, ids[0]), "首个成员前无分割线");
    assert!(divider(cx, ids[1]), "成员间分割线 1");
    assert!(divider(cx, ids[2]), "成员间分割线 2");
}

/// add-structured-ask-questions 3.2: 表单渲染 —— 点预设覆盖自答框、
/// 再编辑以框内文本为准（单一真值 —— spec: activating a preset SHALL
/// replace the field's text ... editing afterwards SHALL stand），且 ask
/// 目标不渲染底部答案框（spec: no bottom answer box is rendered）。
#[gpui::gpui_kit::test]
fn ask_form_preset_overwrites_field_and_edit_stands(cx: &mut TestAppContext) {
    let ask_content = r#"{"questions":[
        {"index":"1","title":"选哪个方案？","content":"正文 A","suggestions":["方案 A","方案 B"]},
        {"index":"2","title":"何时合并？","content":"正文 B"}
    ]}"#;
    let (detail, _ws, ids) = typed_chain(&[("待答问题", MissiveType::AskQuestions, ask_content)]);
    let anchor = ids[0];
    let (handle, view) = open_chain_panel(cx, anchor, detail.clone());
    detail.open_missive(anchor);
    assert!(
        wait_chain_state(cx, &detail, anchor, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );

    let texts = render_texts(handle, &view, cx);
    for t in ["选哪个方案？", "何时合并？", "方案 A", "方案 B"] {
        assert!(
            texts.iter().any(|x| x.contains(t)),
            "表单文本 {t} 在场: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|x| x.contains("回答此问")),
        "ask 目标不渲染底部答案框: {texts:?}"
    );

    // 点预设 → 覆盖第 1 题自答框（单一真值）。
    cx.update_window(handle, |_, window, cx| {
        window.click(format!("missive-preset-{anchor}-0-0"), cx)
    })
    .expect("click preset A");
    let first = cx.update(|cx| view.read(cx).form_answer_text(anchor, 0, cx));
    assert_eq!(first, "方案 A", "点预设即覆盖自答框");

    cx.update_window(handle, |_, window, cx| {
        window.click(format!("missive-preset-{anchor}-0-1"), cx)
    })
    .expect("click preset B");
    let first = cx.update(|cx| view.read(cx).form_answer_text(anchor, 0, cx));
    assert_eq!(first, "方案 B", "再点另一预设再覆盖");

    // 再编辑 → 以框内文本为准（没有独立选中态可赢）。
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_form_answer_text(anchor, 0, "手打的答案", window, cx)
        })
    })
    .expect("edit field");
    let edited = cx.update(|cx| view.read(cx).form_answer_text(anchor, 0, cx));
    assert_eq!(edited, "手打的答案", "编辑后以框内文本为准");

    // 第 2 题无预设：自答框仍在（逐题一框）且初始为空。
    let second = cx.update(|cx| view.read(cx).form_answer_text(anchor, 1, cx));
    assert_eq!(second, "", "第 2 题自答框在场且初始为空");
}

/// 表单链载荷：两题（题1 带预设、题2 手打）+ 共享 context。
const FORM_ASK: &str = r#"{"context":"共享背景","questions":[
    {"index":"1","title":"选哪个方案？","content":"正文 A","suggestions":["方案 A","方案 B"]},
    {"index":"2","title":"何时合并？","content":"正文 B"}
]}"#;

/// 开单成员 ask 表单链窗并等 Ready + 首帧（建表单实体）。
fn open_ask_form_with_port(
    cx: &mut TestAppContext,
    port: Arc<dyn crate::vm::AnswerPort>,
) -> (
    AnyWindowHandle,
    Entity<MissiveChainView>,
    DetailDomain,
    TempWorkspace,
    i64,
) {
    let (detail, ws, ids) =
        typed_chain_with_port(&[("待答问题", MissiveType::AskQuestions, FORM_ASK)], port);
    let anchor = ids[0];
    let (handle, view) = open_chain_panel(cx, anchor, detail.clone());
    detail.open_missive(anchor);
    assert!(
        wait_chain_state(cx, &detail, anchor, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );
    let _ = render_texts(handle, &view, cx); // 首帧建表单实体
    (handle, view, detail, ws, anchor)
}

/// add-structured-ask-questions 3.3: 提交 → vm 组包平铺对账（逐题
/// index+title+答案、context 不进）经既有 submit 端口派发。
#[gpui::gpui_kit::test]
fn ask_form_submit_dispatches_composed_flat_text(cx: &mut TestAppContext) {
    let port = RecordingAnswerPort::handle();
    let (handle, view, _detail, ws, anchor) = open_ask_form_with_port(cx, port.clone());
    port.set_svc(ws.svc.clone());

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_form_answer_text(anchor, 0, "方案 A", window, cx);
            v.set_form_answer_text(anchor, 1, "明天", window, cx);
        })
    })
    .expect("fill answers");
    cx.update_window(handle, |_, window, cx| {
        window.click(format!("missive-ask-submit-{anchor}"), cx)
    })
    .expect("click submit");

    assert!(
        wait_for(cx, |_| port.calls().len() == 1),
        "必须派发一次: {:?}",
        port.calls()
    );
    let (target, text) = &port.calls()[0];
    assert_eq!(*target, anchor, "派发目标 = 表单成员");
    assert!(text.contains("[1] 选哪个方案？\n方案 A"), "题1平铺: {text}");
    assert!(
        text.contains("[2] 何时合并？\n明天"),
        "题2 平铺（缺省 index 补号）: {text}"
    );
    assert!(!text.contains("共享背景"), "context 不进对账: {text}");
}

/// add-structured-ask-questions 3.3: 空题 → 不派发且点名缺答题（spec:
/// nothing SHALL be dispatched and the form SHALL name the questions
/// lacking an answer）。
#[gpui::gpui_kit::test]
fn ask_form_empty_answer_blocks_dispatch_and_names_question(cx: &mut TestAppContext) {
    let port = RecordingAnswerPort::handle();
    let (handle, view, _detail, _ws, anchor) = open_ask_form_with_port(cx, port.clone());

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_form_answer_text(anchor, 0, "方案 A", window, cx)
        })
    })
    .expect("fill first answer");
    cx.update_window(handle, |_, window, cx| {
        window.click(format!("missive-ask-submit-{anchor}"), cx)
    })
    .expect("click submit");
    cx.run_until_parked();

    assert!(port.calls().is_empty(), "空题不得派发: {:?}", port.calls());
    let texts = render_texts(handle, &view, cx);
    let named = texts
        .iter()
        .find(|t| t.contains("无法提交"))
        .cloned()
        .unwrap_or_else(|| panic!("组包错误必须渲染: {texts:?}"));
    assert!(
        named.contains("第 2 题") && named.contains("何时合并？"),
        "点名缺答题: {named}"
    );
    let first = cx.update(|cx| view.read(cx).form_answer_text(anchor, 0, cx));
    assert_eq!(first, "方案 A", "已填文本保留");
}

/// add-structured-ask-questions 3.3: 单飞 —— 在途再点零新分发（spec:
/// Answer submission is single-flight）。
#[gpui::gpui_kit::test]
fn ask_form_submit_is_single_flight(cx: &mut TestAppContext) {
    let port = HoldingPort::handle();
    let (handle, view, _detail, _ws, anchor) = open_ask_form_with_port(cx, port.clone());

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_form_answer_text(anchor, 0, "方案 A", window, cx);
            v.set_form_answer_text(anchor, 1, "明天", window, cx);
        })
    })
    .expect("fill answers");
    cx.update_window(handle, |_, window, cx| {
        window.click(format!("missive-ask-submit-{anchor}"), cx)
    })
    .expect("click submit");
    assert!(
        wait_for(cx, |_| port.calls().len() == 1),
        "首次提交必须分发一次: {:?}",
        port.calls()
    );
    let texts = render_texts(handle, &view, cx);
    assert!(
        texts.iter().any(|t| t.contains("提交 (发送中)")),
        "单飞态渲染: {texts:?}"
    );
    // 在途再点：零新分发（无 handler + 域侧 InFlight 双保险）
    let _ = cx.update_window(handle, |_, window, cx| {
        window.click(format!("missive-ask-submit-{anchor}"), cx)
    });
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(50));
    cx.run_until_parked();
    assert_eq!(
        port.calls().len(),
        1,
        "在途不得二次分发: {:?}",
        port.calls()
    );
}

/// add-structured-ask-questions 3.3: 失败 —— 点名原因、已填文本保留、
/// Failed 放行重试（spec: keeps its entered text so the answer can be
/// retried）。
#[gpui::gpui_kit::test]
fn ask_form_failure_keeps_text_and_allows_retry(cx: &mut TestAppContext) {
    let port = FailingPort::handle();
    let (handle, view, detail, _ws, anchor) = open_ask_form_with_port(cx, port.clone());

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_form_answer_text(anchor, 0, "方案 A", window, cx);
            v.set_form_answer_text(anchor, 1, "明天", window, cx);
        })
    })
    .expect("fill answers");
    cx.update_window(handle, |_, window, cx| {
        window.click(format!("missive-ask-submit-{anchor}"), cx)
    })
    .expect("click submit");

    let failed = wait_for(cx, |_| {
        detail
            .snapshot()
            .and_then(|s| {
                s.entries
                    .get(&ObjectKey::Missive(anchor))
                    .map(|e| e.body.clone())
            })
            .is_some_and(|body| match body {
                crate::vm::EntryBody::Missive { answer, .. } => {
                    matches!(answer, crate::vm::AnswerFlow::Failed(r) if r.contains("boom"))
                }
                _ => false,
            })
    });
    assert!(failed, "失败必须点名原因");

    let texts = render_texts(handle, &view, cx);
    assert!(
        texts.iter().any(|t| t.contains("回答失败: boom")),
        "失败行渲染: {texts:?}"
    );
    let first = cx.update(|cx| view.read(cx).form_answer_text(anchor, 0, cx));
    let second = cx.update(|cx| view.read(cx).form_answer_text(anchor, 1, cx));
    assert_eq!(first, "方案 A", "失败保留题1文本");
    assert_eq!(second, "明天", "失败保留题2文本");

    // Failed 放行重试（域侧同口径）。
    cx.update_window(handle, |_, window, cx| {
        window.click(format!("missive-ask-submit-{anchor}"), cx)
    })
    .expect("retry submit");
    assert!(
        wait_for(cx, |_| port.calls().len() == 2),
        "重试必须再派发: {:?}",
        port.calls()
    );
}

/// add-structured-ask-questions 4.1 端到端（详情半程）：造
/// ask_questions 书信 → 链详情表单作答 → Complete→Create→Complete 落
/// ack_questions、链刷新现对账文本、表单随问题离开 `new` 消失。
/// （root 侧 answer.rs e2e 钉 exec→送达→记录半程；旧 default 问题的
/// 答案框路径由既有 answer_box 测试组钉。）
#[gpui::gpui_kit::test]
fn ask_form_end_to_end_lands_ack_in_refreshed_chain(cx: &mut TestAppContext) {
    let port = RecordingAnswerPort::handle();
    let (handle, view, detail, ws, anchor) = open_ask_form_with_port(cx, port.clone());
    port.set_svc(ws.svc.clone());

    // 表单作答（题1 预设、题2 手打）→ 提交
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_form_answer_text(anchor, 0, "方案 A", window, cx);
            v.set_form_answer_text(anchor, 1, "明天", window, cx);
        })
    })
    .expect("fill answers");
    cx.update_window(handle, |_, window, cx| {
        window.click(format!("missive-ask-submit-{anchor}"), cx)
    })
    .expect("click submit");

    // 记录三连落地 → 链刷新：Q+A 双 PhaseDone、单飞位回 Idle
    let grew = wait_for(cx, |_| {
        detail.snapshot().is_some_and(|snap| {
            snap.entries
                .get(&ObjectKey::Missive(anchor))
                .map(|e| match &e.body {
                    crate::vm::EntryBody::Missive { chain, answer, .. } => {
                        chain.len() == 2
                            && chain
                                .iter()
                                .all(|m| m.status == missive_subsystem::contract::Status::PhaseDone)
                            && *answer == crate::vm::AnswerFlow::Idle
                    }
                    _ => false,
                })
                .unwrap_or(false)
        })
    });
    assert!(grew, "刷新后链必须 Q+A: {:?}", port.calls());
    assert_eq!(port.calls().len(), 1, "恰好一次派发");

    // 对账文本现于链上（逐题 index+title+答案）
    let texts = render_texts(handle, &view, cx);
    for t in ["[1] 选哪个方案？", "方案 A", "[2] 何时合并？", "明天"] {
        assert!(
            texts.iter().any(|x| x.contains(t)),
            "对账文本 {t} 在场: {texts:?}"
        );
    }
    // A 成员体裁 = ack_questions（直读域快照钉体裁）
    let chain = detail
        .snapshot()
        .and_then(|snap| {
            snap.entries
                .get(&ObjectKey::Missive(anchor))
                .map(|e| match &e.body {
                    crate::vm::EntryBody::Missive { chain, .. } => chain.clone(),
                    _ => vec![],
                })
        })
        .unwrap_or_default();
    let a = chain
        .iter()
        .find(|m| m.prev == Some(anchor))
        .expect("A 必须在");
    assert_eq!(
        a.missive_type,
        missive_subsystem::contract::MissiveType::AckQuestions,
        "答案体裁派生"
    );
    // 表单随问题离开 new 消失（无提交行、无底部答案框）
    assert!(
        !texts.iter().any(|t| t.contains("提交")),
        "表单必须消失: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("回答此问")),
        "无底部答案框: {texts:?}"
    );
}

/// 取链失败 → 错误页点名原因（spec: A failed chain request shows the
/// reason —— 绝不伪装空内容）。
#[gpui::gpui_kit::test]
fn chain_viewer_shows_error_page_on_failed_fetch(cx: &mut TestAppContext) {
    let detail = test_detail(); // missive 服务缺位
    let (handle, view) = open_chain_panel(cx, 7, detail.clone());
    detail.open_missive(7);
    assert!(
        wait_chain_state(cx, &detail, 7, |s| matches!(s, EntryState::Failed { .. })),
        "必须落 Failed"
    );
    let texts = render_texts(handle, &view, cx);
    assert!(
        texts
            .iter()
            .any(|t| t.contains("无法显示书信链") && t.contains("书信服务未就绪")),
        "错误页点名原因: {texts:?}"
    );
}

/// 标题两阶段：占位 `书信 #<id>` → 链头标题（spec/design D6 —— 邮件线程
/// subject 语义）。
#[gpui::gpui_kit::test]
fn chain_title_lands_head_title_after_chain(cx: &mut TestAppContext) {
    let (detail, _ws, ids) = test_detail_chain();
    let (handle, view) = open_chain_panel(cx, ids.head, detail.clone());

    // 链未取：占位标题
    let _ = render_texts(handle, &view, cx);
    let placeholder = cx.update(|cx| view.read(cx).title.clone());
    assert_eq!(
        placeholder.as_ref(),
        format!("书信 #{}", ids.head),
        "链未达占位"
    );

    // 开签取链 → 标题落链头
    detail.open_missive(ids.head);
    assert!(
        wait_chain_state(cx, &detail, ids.head, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );
    let _ = render_texts(handle, &view, cx);
    let landed = cx.update(|cx| view.read(cx).title.clone());
    assert_eq!(landed.as_ref(), "链头标题", "标题 = 链头标题");
}

// ================= add-missive-chain-scroll: 链体滚动 =================

/// 读元素末帧 bounds（`find` 收含不可见注册 —— 滚出视野的成员也能读）。
fn bounds_of(handle: AnyWindowHandle, id: String, cx: &mut TestAppContext) -> Bounds<Pixels> {
    cx.update_window(handle, move |_, window, _| window.find(id).bounds())
        .expect("read bounds")
}

/// bounds 是否整块落在 pane 内（原点与右下角都不越界）。
fn inside(pane: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    b.origin.y >= pane.origin.y
        && b.origin.x >= pane.origin.x
        && b.origin.y + b.size.height <= pane.origin.y + pane.size.height
        && b.origin.x + b.size.width <= pane.origin.x + pane.size.width
}

/// add-missive-chain-scroll 2.1: 超高链体滚到链尾 —— 滚动前链尾成员 /
/// 回答框 bounds 落在 pane 之外，滚到底后进入 pane，显示内容不变
/// （spec: Chain content beyond the pane height is scrollable）。
#[gpui::gpui_kit::test]
fn chain_body_scrolls_to_tail(cx: &mut TestAppContext) {
    // 八个 common 成员撑高链体（600px pane 装不下）+ 链尾回答框。
    let owned: Vec<(String, MissiveType, String)> = (0..8)
        .map(|i| {
            (
                format!("滚动成员 {i}"),
                MissiveType::Common,
                format!("滚动成员 {i} 的正文：一段用于撑高链体的示例文本，用来钉滚动位移。"),
            )
        })
        .collect();
    let members: Vec<(&str, MissiveType, &str)> = owned
        .iter()
        .map(|(t, k, c)| (t.as_str(), *k, c.as_str()))
        .collect();
    let (detail, _ws, ids) = typed_chain(&members);
    let anchor = ids[0];
    let (handle, view) = open_chain_panel(cx, anchor, detail.clone());
    detail.open_missive(anchor);
    assert!(
        wait_chain_state(cx, &detail, anchor, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );
    let _ = render_texts(handle, &view, cx);

    let tail = format!("missive-node-{}", ids[ids.len() - 1]);
    let pane = bounds_of(handle, "missive-chain-pane".into(), cx);
    // 滚动条 overlay（design D4）：铺满 pane，轨道贴右缘。
    let overlay = bounds_of(handle, "missive-chain-scrollbar".into(), cx);
    assert_eq!(overlay, pane, "滚动条 overlay 铺满 pane");
    let (offset0, max0) = cx.update(|cx| view.read(cx).chain_scroll_state());
    assert_eq!(offset0.y, px(0.), "初始在顶部");
    assert!(
        max0.y > px(0.),
        "超高链有滚动范围 → 滚动条会显示: max_offset={max0:?}"
    );
    let pane_bottom = pane.origin.y + pane.size.height;
    let tail_before = bounds_of(handle, tail.clone(), cx);
    let answer_before = bounds_of(handle, "answer-box".into(), cx);
    assert!(
        tail_before.origin.y >= pane_bottom,
        "滚动前链尾成员在 pane 之外: tail={tail_before:?} pane={pane:?}"
    );
    assert!(
        answer_before.origin.y >= pane_bottom,
        "滚动前回答框在 pane 之外: answer={answer_before:?} pane={pane:?}"
    );

    // 滚轮滚到底（链尾与回答框可滚入视野）。
    cx.update_window(handle, |_, window, cx| {
        window.scroll(
            "missive-chain-body",
            ScrollDelta::Pixels(point(px(0.), px(-4000.))),
            cx,
        );
    })
    .expect("scroll chain body");

    let pane_after = bounds_of(handle, "missive-chain-pane".into(), cx);
    assert_eq!(pane_after, pane, "滚动只改可见部分，pane 不动");
    let tail_after = bounds_of(handle, tail, cx);
    let answer_after = bounds_of(handle, "answer-box".into(), cx);
    assert!(
        inside(pane, tail_after),
        "滚动后链尾成员进入 pane: tail={tail_after:?} pane={pane:?}"
    );
    assert!(
        inside(pane, answer_after),
        "滚动后回答框进入 pane: answer={answer_after:?} pane={pane:?}"
    );
    let (offset1, max1) = cx.update(|cx| view.read(cx).chain_scroll_state());
    assert!(
        offset1.y < px(0.),
        "滚动后偏移为负 → 滚动条 thumb 跟随: offset={offset1:?}"
    );
    assert!(max1.y > px(0.), "滚动范围仍在: max_offset={max1:?}");
    // 显示内容不变（spec scenario: the displayed chain content is unchanged）。
    let texts = render_texts(handle, &view, cx);
    for t in ["滚动成员 0", "滚动成员 7"] {
        assert!(
            texts.iter().any(|x| x.contains(t)),
            "内容 {t} 在场: {texts:?}"
        );
    }
    assert!(
        texts.iter().any(|x| x.contains("回答此问")),
        "回答框仍渲染: {texts:?}"
    );
}

/// add-missive-chain-scroll 2.2: 短链完整显示无需滚动 —— 回答框 bounds
/// 在 pane 内，内容不超高时滚动零位移（spec scenario: A fitting chain
/// displays in full）。
#[gpui::gpui_kit::test]
fn fitting_chain_shows_whole_chain_without_scrolling(cx: &mut TestAppContext) {
    let (detail, _ws, ids) = test_detail_chain(); // 三成员 + 链尾回答框
    let anchor = ids.mid;
    let (handle, view) = open_chain_panel(cx, anchor, detail.clone());
    detail.open_missive(anchor);
    assert!(
        wait_chain_state(cx, &detail, anchor, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );
    let _ = render_texts(handle, &view, cx);

    let pane = bounds_of(handle, "missive-chain-pane".into(), cx);
    let head_before = bounds_of(handle, format!("missive-node-{}", ids.head), cx);
    let (offset0, max0) = cx.update(|cx| view.read(cx).chain_scroll_state());
    assert_eq!(offset0.y, px(0.), "初始在顶部");
    assert!(
        max0.y == px(0.),
        "短链无滚动范围 → 不显示滚动条: max_offset={max0:?}"
    );
    assert!(
        inside(pane, head_before),
        "短链首成员本就在 pane 内: head={head_before:?} pane={pane:?}"
    );

    cx.update_window(handle, |_, window, cx| {
        window.scroll(
            "missive-chain-body",
            ScrollDelta::Pixels(point(px(0.), px(-4000.))),
            cx,
        );
    })
    .expect("scroll fitting chain body");

    let answer = bounds_of(handle, "answer-box".into(), cx);
    assert!(
        inside(pane, answer),
        "回答框完整在 pane 内: answer={answer:?} pane={pane:?}"
    );
    let head_after = bounds_of(handle, format!("missive-node-{}", ids.head), cx);
    assert_eq!(head_before, head_after, "不超高 → 滚动零位移");
    let (offset1, max1) = cx.update(|cx| view.read(cx).chain_scroll_state());
    assert_eq!(offset1.y, px(0.), "不超高 → 滚不动");
    assert_eq!(max1.y, px(0.), "滚动范围恒为 0 → 滚动条不显示");
}

/// add-missive-chain-scroll 2.2: Loading / Failed 页仍填满 pane 且不随
/// 滚动移动（spec scenario: Loading and error pages stay fixed）。
#[gpui::gpui_kit::test]
fn loading_and_failed_pages_stay_fixed(cx: &mut TestAppContext) {
    // Loading：entry 缺位 → 防御渲染 Loading 页。
    let detail = test_detail();
    let (handle, view) = open_chain_panel(cx, 42, detail);
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    let _ = render_texts(handle, &view, cx);
    let pane = bounds_of(handle, "missive-chain-pane".into(), cx);
    let loading = bounds_of(handle, "detail-loading".into(), cx);
    assert_eq!(loading, pane, "Loading 页填满 pane");
    let has_scrollbar = cx
        .update_window(handle, |_, window, _| {
            window.try_find("missive-chain-scrollbar").is_some()
        })
        .expect("read window");
    assert!(!has_scrollbar, "Loading 页不叠滚动条 overlay");
    cx.update_window(handle, |_, window, cx| {
        window.scroll(
            "missive-chain-pane",
            ScrollDelta::Pixels(point(px(0.), px(-4000.))),
            cx,
        );
    })
    .expect("scroll loading page");
    let loading_after = bounds_of(handle, "detail-loading".into(), cx);
    assert_eq!(loading_after, pane, "Loading 页不随滚动移动");

    // Failed：书信服务缺位 → 错误页点名原因。
    let detail = test_detail();
    let (handle, view) = open_chain_panel(cx, 7, detail.clone());
    detail.open_missive(7);
    assert!(
        wait_chain_state(cx, &detail, 7, |s| matches!(s, EntryState::Failed { .. })),
        "必须落 Failed"
    );
    let _ = render_texts(handle, &view, cx);
    let pane = bounds_of(handle, "missive-chain-pane".into(), cx);
    let error = bounds_of(handle, "detail-error".into(), cx);
    assert_eq!(error, pane, "错误页填满 pane");
    let has_scrollbar = cx
        .update_window(handle, |_, window, _| {
            window.try_find("missive-chain-scrollbar").is_some()
        })
        .expect("read window");
    assert!(!has_scrollbar, "Failed 页不叠滚动条 overlay");
    cx.update_window(handle, |_, window, cx| {
        window.scroll(
            "missive-chain-pane",
            ScrollDelta::Pixels(point(px(0.), px(-4000.))),
            cx,
        );
    })
    .expect("scroll error page");
    let error_after = bounds_of(handle, "detail-error".into(), cx);
    assert_eq!(error_after, pane, "错误页不随滚动移动");
}

// ================= add-agent-ask-tool 4.x: 回答框 =================

/// 扣住回执的记录口（InFlight 持续 —— 单飞断言）。
struct HoldingPort {
    calls: std::sync::Mutex<Vec<(i64, String)>>,
    _held: std::sync::Mutex<Vec<app_core::tokio::sync::oneshot::Sender<Result<(), String>>>>,
}

impl HoldingPort {
    fn handle() -> Arc<Self> {
        Arc::new(HoldingPort {
            calls: std::sync::Mutex::new(Vec::new()),
            _held: std::sync::Mutex::new(Vec::new()),
        })
    }
    fn calls(&self) -> Vec<(i64, String)> {
        self.calls.lock().expect("holding port").clone()
    }
}

impl crate::vm::AnswerPort for HoldingPort {
    fn submit(&self, id: i64, text: String) -> app_core::contract::PortFuture<Result<(), String>> {
        self.calls.lock().expect("holding port").push((id, text));
        let (tx, rx) = app_core::tokio::sync::oneshot::channel();
        self._held.lock().expect("holding port").push(tx); // 扣住 → InFlight 持续
        Box::pin(async move { rx.await.unwrap_or_else(|_| Err("closed".to_string())) })
    }
}

/// 恒失败口（Err 回执 → Failed 态点名 + 保文）。
struct FailingPort(std::sync::Mutex<Vec<(i64, String)>>);

impl FailingPort {
    fn handle() -> Arc<Self> {
        Arc::new(FailingPort(std::sync::Mutex::new(Vec::new())))
    }
    fn calls(&self) -> Vec<(i64, String)> {
        self.0.lock().expect("failing port").clone()
    }
}

impl crate::vm::AnswerPort for FailingPort {
    fn submit(&self, id: i64, text: String) -> app_core::contract::PortFuture<Result<(), String>> {
        self.0.lock().expect("failing port").push((id, text));
        Box::pin(async { Err("boom".to_string()) })
    }
}

/// 真记录口（三连后回 Ok —— 刷新出 A、框消失与真录等价；宿主
/// `record_answer` 的测试侧同构，detail-content 不依赖主 crate）。
struct RecordingAnswerPort {
    svc: std::sync::OnceLock<
        app_core::kameo::actor::ActorRef<missive_subsystem::service::MissiveService>,
    >,
    calls: std::sync::Mutex<Vec<(i64, String)>>,
    handle: app_core::tokio::runtime::Handle,
}

impl RecordingAnswerPort {
    fn handle() -> Arc<Self> {
        Arc::new(RecordingAnswerPort {
            svc: std::sync::OnceLock::new(),
            calls: std::sync::Mutex::new(Vec::new()),
            handle: chain_rt().handle().clone(),
        })
    }
    fn set_svc(
        &self,
        svc: app_core::kameo::actor::ActorRef<missive_subsystem::service::MissiveService>,
    ) {
        let _ = self.svc.set(svc);
    }
    fn calls(&self) -> Vec<(i64, String)> {
        self.calls.lock().expect("recording port").clone()
    }
}

/// 单次结构化操作（tell + oneshot + 截止）。
async fn op_call(
    svc: &app_core::kameo::actor::ActorRef<missive_subsystem::service::MissiveService>,
    op: missive_subsystem::ops::ParsedRequest,
) -> Result<missive_subsystem::contract::MissiveSnapshot, missive_subsystem::contract::OpError> {
    use missive_subsystem::contract::OpCall;
    let (tx, rx) = app_core::tokio::sync::oneshot::channel();
    svc.tell(OpCall { op, reply: tx })
        .try_send()
        .map_err(|_| missive_subsystem::contract::OpError::Store("unreachable".into()))?;
    match app_core::tokio::time::timeout(missive_subsystem::vm::VM_ASK_TIMEOUT, rx).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(missive_subsystem::contract::OpError::Store(
            "stopped".into(),
        )),
        Err(_) => Err(missive_subsystem::contract::OpError::Store(
            "timed out".into(),
        )),
    }
}

/// 三连（Complete Q → Create A(prev=Q) → Complete A）；答案体裁派生与
/// 根侧 `record_answer` 同规则（ask → ack、其余照存），会话对接收方同
/// 口径（标题/身份断言在 vm 级 record 测试）。
async fn record_triple(
    svc: &app_core::kameo::actor::ActorRef<missive_subsystem::service::MissiveService>,
    question: i64,
    text: &str,
) -> Result<(), String> {
    use missive_subsystem::contract::{
        Actor, ActorType, CompleteReq, CreateReq, GetChain, MissiveType,
    };
    use missive_subsystem::ops::ParsedRequest;
    let chain = svc
        .ask(GetChain { id: question })
        .await
        .map_err(|_| "书信服务不可达".to_string())?
        .map_err(|e| format!("取链: {e}"))?;
    let q = chain
        .into_iter()
        .find(|m| m.id == question)
        .ok_or_else(|| "问题不存在".to_string())?;
    let answer_type = match q.missive_type {
        MissiveType::AskQuestions => MissiveType::AckQuestions,
        other => other,
    };
    op_call(svc, ParsedRequest::Complete(CompleteReq { id: question }))
        .await
        .map_err(|e| format!("complete q: {e}"))?;
    let snap = op_call(
        svc,
        ParsedRequest::Create(CreateReq {
            title: "Re: 回答".into(),
            content: text.to_string(),
            missive_type: answer_type,
            from_session: None,
            to_session: (q.from.kind == ActorType::Agent).then(|| q.from.id.clone()),
            from: Actor {
                kind: ActorType::User,
                id: "operator".into(),
            },
            to: Actor {
                kind: ActorType::Agent,
                id: "agent-stub".into(),
            },
            solution: None,
            project: None,
            prev: Some(question),
        }),
    )
    .await
    .map_err(|e| format!("create a: {e}"))?;
    let answer = snap
        .missives
        .iter()
        .chain(snap.finished.iter())
        .map(|m| m.id)
        .max()
        .ok_or_else(|| "空快照".to_string())?;
    op_call(svc, ParsedRequest::Complete(CompleteReq { id: answer }))
        .await
        .map_err(|e| format!("complete a: {e}"))?;
    Ok(())
}

impl crate::vm::AnswerPort for RecordingAnswerPort {
    fn submit(&self, id: i64, text: String) -> app_core::contract::PortFuture<Result<(), String>> {
        self.calls
            .lock()
            .expect("recording port")
            .push((id, text.clone()));
        let Some(svc) = self.svc.get().cloned() else {
            return Box::pin(async { Err("svc 未注入".into()) });
        };
        let handle = self.handle.clone();
        Box::pin(async move {
            let (tx, rx) = app_core::tokio::sync::oneshot::channel();
            handle.spawn(async move {
                let outcome = record_triple(&svc, id, &text).await;
                let _ = tx.send(outcome);
            });
            rx.await
                .unwrap_or_else(|_| Err("record channel closed".into()))
        })
    }
}

/// 4.1 (spec: An unanswered question gets an answer box)：待答链渲染回答框。
#[gpui::gpui_kit::test]
fn answer_box_appears_for_unanswered_question(cx: &mut TestAppContext) {
    let (detail, _ws, ids) = test_detail_chain();
    let (handle, view) = open_chain_panel(cx, ids.mid, detail.clone());
    detail.open_missive(ids.mid);
    assert!(
        wait_chain_state(cx, &detail, ids.mid, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );
    let texts = render_texts(handle, &view, cx);
    assert!(
        texts.iter().any(|t| t.contains("回答此问")),
        "回答框标签在场: {texts:?}"
    );
    assert!(texts.iter().any(|t| t == "回答"), "提交钮在场: {texts:?}");
}

/// 4.1 (spec: An answered chain has no answer box)：全 PhaseDone 无框。
#[gpui::gpui_kit::test]
fn answered_chain_shows_no_answer_box(cx: &mut TestAppContext) {
    let (detail, _ws, id) = test_detail_answered();
    let (handle, view) = open_chain_panel(cx, id, detail.clone());
    detail.open_missive(id);
    assert!(
        wait_chain_state(cx, &detail, id, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );
    let texts = render_texts(handle, &view, cx);
    assert!(
        !texts.iter().any(|t| t.contains("回答此问")),
        "已答链不得有回答框: {texts:?}"
    );
}

/// 4.1 (spec: Answer submission is single-flight)：在途渲染"发送中"、
/// 二次点击零分发。
#[gpui::gpui_kit::test]
fn answer_submit_is_single_flight(cx: &mut TestAppContext) {
    let port = HoldingPort::handle();
    let (detail, _ws, ids) = test_detail_chain_with_port(port.clone());
    let (handle, view) = open_chain_panel(cx, ids.mid, detail.clone());
    detail.open_missive(ids.mid);
    assert!(
        wait_chain_state(cx, &detail, ids.mid, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );
    let _ = render_texts(handle, &view, cx); // 首帧建输入框
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_answer_text("答：好", window, cx))
    })
    .expect("set text");
    cx.update_window(handle, |_, window, cx| window.click("answer-submit", cx))
        .expect("click submit");
    assert!(
        wait_for(cx, |_| port.calls().len() == 1),
        "首次提交必须分发一次: {:?}",
        port.calls()
    );
    let texts = render_texts(handle, &view, cx);
    assert!(
        texts.iter().any(|t| t.contains("回答 (发送中)")),
        "单飞态渲染: {texts:?}"
    );
    // 在途再点：零新分发（无 handler + 域侧 InFlight 双保险）
    let _ = cx.update_window(handle, |_, window, cx| window.click("answer-submit", cx));
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(50));
    cx.run_until_parked();
    assert_eq!(
        port.calls().len(),
        1,
        "在途不得二次分发: {:?}",
        port.calls()
    );
}

/// 4.2 (spec: A successful answer refreshes the chain)：真录三连 → 刷新
/// 出 A 成员、回答框消失、无失败行。
#[gpui::gpui_kit::test]
fn answer_submit_refreshes_chain_and_clears_box(cx: &mut TestAppContext) {
    let port = RecordingAnswerPort::handle();
    let (detail, ws, ids) = test_detail_chain_with_port(port.clone());
    port.set_svc(ws.svc.clone());
    let (handle, view) = open_chain_panel(cx, ids.mid, detail.clone());
    detail.open_missive(ids.mid);
    assert!(
        wait_chain_state(cx, &detail, ids.mid, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );
    let _ = render_texts(handle, &view, cx);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_answer_text("答：好", window, cx))
    })
    .expect("set text");
    cx.update_window(handle, |_, window, cx| window.click("answer-submit", cx))
        .expect("click submit");

    // 真录完成 → 域刷新 → 链长出 A（全 PhaseDone）
    let grew = wait_for(cx, |_| {
        detail.snapshot().is_some_and(|snap| {
            snap.entries
                .get(&ObjectKey::Missive(ids.mid))
                .map(|e| match &e.body {
                    crate::vm::EntryBody::Missive { chain, answer, .. } => {
                        chain.len() == 4
                            && chain
                                .iter()
                                .all(|m| m.status == missive_subsystem::contract::Status::PhaseDone)
                            && *answer == crate::vm::AnswerFlow::Idle
                    }
                    _ => false,
                })
                .unwrap_or(false)
        })
    });
    assert!(grew, "刷新后链必须长出已答 A: {:?}", port.calls());

    let texts = render_texts(handle, &view, cx);
    assert!(
        texts.iter().any(|t| t.contains("Re: 回答")),
        "A 成员渲染: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("回答此问")),
        "框必须消失: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("回答失败")),
        "无失败行: {texts:?}"
    );
}

/// 4.2 (spec: A failed submission keeps the answer for retry)：失败点名、
/// 框在、文本保留。
#[gpui::gpui_kit::test]
fn answer_failure_names_reason_and_keeps_text(cx: &mut TestAppContext) {
    let port = FailingPort::handle();
    let (detail, _ws, ids) = test_detail_chain_with_port(port.clone());
    let (handle, view) = open_chain_panel(cx, ids.mid, detail.clone());
    detail.open_missive(ids.mid);
    assert!(
        wait_chain_state(cx, &detail, ids.mid, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );
    let _ = render_texts(handle, &view, cx);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_answer_text("答：好", window, cx))
    })
    .expect("set text");
    cx.update_window(handle, |_, window, cx| window.click("answer-submit", cx))
        .expect("click submit");

    let failed = wait_for(cx, |_| {
        detail
            .snapshot()
            .and_then(|s| {
                s.entries
                    .get(&ObjectKey::Missive(ids.mid))
                    .map(|e| e.body.clone())
            })
            .is_some_and(|body| match body {
                crate::vm::EntryBody::Missive { answer, .. } => {
                    matches!(answer, crate::vm::AnswerFlow::Failed(r) if r.contains("boom"))
                }
                _ => false,
            })
    });
    assert!(failed, "失败必须点名原因");
    let texts = render_texts(handle, &view, cx);
    assert!(
        texts.iter().any(|t| t.contains("回答失败: boom")),
        "失败行渲染: {texts:?}"
    );
    assert_eq!(port.calls().len(), 1, "分发一次");
    assert!(
        texts.iter().any(|t| t.contains("回答此问")),
        "框必须还在: {texts:?}"
    );
    let text = cx.update(|cx| view.read(cx).answer_text(cx));
    assert_eq!(text, "答：好", "失败保留答案文本（可重试）");
}

/// 4.3 (MODIFIED: All viewers are read-only)：回答框是动作面 ——
/// 编辑它绝不改动持链内容与显示。
#[gpui::gpui_kit::test]
fn typing_in_answer_box_never_modifies_chain(cx: &mut TestAppContext) {
    let (detail, _ws, ids) = test_detail_chain();
    let (handle, view) = open_chain_panel(cx, ids.mid, detail.clone());
    detail.open_missive(ids.mid);
    assert!(
        wait_chain_state(cx, &detail, ids.mid, |s| matches!(s, EntryState::Ready)),
        "链落地"
    );
    let _ = render_texts(handle, &view, cx);
    let chain_fields = |detail: &DetailDomain| -> Vec<(i64, String, String)> {
        detail
            .snapshot()
            .and_then(|s| {
                s.entries
                    .get(&ObjectKey::Missive(ids.mid))
                    .map(|e| e.body.clone())
            })
            .map(|body| match body {
                crate::vm::EntryBody::Missive { chain, .. } => chain
                    .iter()
                    .map(|m| (m.id, m.title.clone(), m.status.to_string()))
                    .collect(),
                _ => Vec::new(),
            })
            .unwrap_or_default()
    };
    let before = chain_fields(&detail);
    let before_texts = render_texts(handle, &view, cx);

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_answer_text("HACKED", window, cx))
    })
    .expect("set text");
    cx.run_until_parked();

    assert_eq!(chain_fields(&detail), before, "编辑回答框不得改动持链内容");
    let after_texts = render_texts(handle, &view, cx);
    // 链节点显示不变（回答框自身的值除外 —— 它不是链内容）
    let strip_box = |texts: &[String]| -> Vec<String> {
        texts
            .iter()
            .filter(|t| !t.contains("HACKED"))
            .cloned()
            .collect()
    };
    assert_eq!(
        strip_box(&after_texts),
        strip_box(&before_texts),
        "链显示不变"
    );
}
