//! task 3.1/3.2/3.3 view 测试：内容渲染（读域快照、零读盘）、只读、
//! md 双态切换、Dirty chrome（仅[重载]、恒一格、点击重载生效）。
//!
//! 驱动形态（cpp `panel_tests` 同款）：面板作根开窗 + 真
//! `DetailDomain`（file-service 真 actor）—— 全链路与生产同轨。

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Focusable, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use super::md::{MdView, ToggleMdView, ViewMode};
use super::missive::MissiveChainView;
use super::text::PureTextView;
use crate::test_fixtures::{TempWorkspace, complete_missive, create_missive};
use crate::vm::{DetailDomain, EntryState, ObjectKey, QueueOpener};
use file_service::contract::FileChanged;
use file_service::contract::FileEvent;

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

/// 真域（file-service 真 actor；测试静态 runtime —— GUI 主线程不在
/// tokio 上下文，asset `vm_runtime` 同款惰性自持）。
fn test_detail() -> DetailDomain {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    let rt = RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("detail-view-test")
            .build()
            .expect("detail view test runtime")
    });
    let svc = file_service::spawn_service(rt.handle(), || {}).expect("spawn file-service");
    DetailDomain::spawn(Some(svc), None, Arc::new(QueueOpener::new()))
}

/// 三链成员 id（head → mid → tail；mid = 中间开签点）。
#[derive(Clone, Copy)]
struct ChainIds {
    head: i64,
    mid: i64,
}

/// 真域 + 已绑书信服务 + 三链（A(PhaseDone) → B(PhaseDone) → C(new)）。
/// 返回 `TempWorkspace` 由调用方保活（服务句柄与库目录随它）；同步测试
/// 经 `block_on` 建链（测试线程不在 tokio 内）。
fn test_detail_chain() -> (DetailDomain, TempWorkspace, ChainIds) {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    let rt = RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("detail-chain-view-test")
            .build()
            .expect("detail chain view test runtime")
    });
    let (ws, ids) = rt.block_on(async {
        let ws = TempWorkspace::new(rt.handle()).await;
        let head = create_missive(&ws.svc, None, "链头标题").await;
        complete_missive(&ws.svc, head).await;
        let mid = create_missive(&ws.svc, Some(head), "中段标题").await;
        complete_missive(&ws.svc, mid).await;
        // 尾节点（new）—— 只进链，id 不需断言（渲染侧按标题断言）
        create_missive(&ws.svc, Some(mid), "尾段标题").await;
        (
            ws,
            ChainIds {
                head,
                mid,
            },
        )
    });
    let detail = DetailDomain::spawn(None, Some(ws.svc.clone()), Arc::new(QueueOpener::new()));
    (detail, ws, ids)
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
fn render_texts<V: gpui_kit::Render>(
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
        gpui_kit::base::test_support::texts(window)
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
    cx.update(gpui_kit::init);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| PureTextView::new(path, detail, window, cx)),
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
    cx.update(gpui_kit::init);
    // standalone 面板无 TerminalApp —— 切换键位自 bind (app.rs
    // platform_binding 同款载荷; context=None 任意 context 匹配)。
    cx.update(|cx| {
        let binding = gpui_kit::KeyBinding::load(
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
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| MdView::new(path, detail, window, cx)),
        )
        .expect("open md window")
    });
    cx.run_until_parked();
    (handle, view)
}

// ================= task 3.1: text viewer =================

/// 内容经域快照渲染 + 只读双保险 + cursor 0 + 无保存口
/// （spec: content from domain / read-only / opens at file start）。
#[gpui_kit::test]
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
    assert_eq!(cursor, 0, "打开即文件开头 (replace_all 承接 default_value 语义)");
    assert!(value.contains("fn view31_probe()"), "editor 灌入: {value:?}");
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
#[gpui_kit::test]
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
        texts.iter().any(|t| t.contains("无法显示文件")
            && t.contains("file not found")),
        "错误页点名原因: {texts:?}"
    );
    let _ = view;
}

// ================= task 3.2: md viewer =================

/// 默认渲染态 + 渲染内容在场 + 切换就地（双态实体不重建）。
#[gpui_kit::test]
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
    let has_suffix = cx.update_window(handle, |_, window, cx| {
        view.update(cx, |p, cx| {
            gpui_kit::component::dock::Panel::title_suffix(p, window, cx).is_some()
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
#[gpui_kit::test]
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
#[gpui_kit::test]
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
    detail.inject(FileEvent::FileChanged(FileChanged {
        path: f.0.clone(),
    }));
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
    assert_eq!(
        v_after_first,
        v_before + 1,
        "首次变更加一版"
    );

    // 重复变更: 幂等 —— 不再 bump、chrome 恒一格
    detail.inject(FileEvent::FileChanged(FileChanged {
        path: f.0.clone(),
    }));
    detail.inject(FileEvent::FileChanged(FileChanged {
        path: f.0.clone(),
    }));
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
#[gpui_kit::test]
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
        .update_window(handle, |_, window, _| window.try_find("detail-loading").is_some())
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
    cx.update(gpui_kit::init);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| MissiveChainView::new(anchor, detail, window, cx)),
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
#[gpui_kit::test]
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
#[gpui_kit::test]
fn chain_viewer_renders_whole_chain_fields_readonly(cx: &mut TestAppContext) {
    let (detail, _ws, ids) = test_detail_chain();
    let (handle, view) = open_chain_panel(cx, ids.mid, detail.clone());
    detail.open_missive(ids.mid);
    assert!(
        wait_chain_state(cx, &detail, ids.mid, |s| matches!(
            s,
            EntryState::Ready
        )),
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
        texts.iter().any(|x| x.contains("agent:agent-1 → user:user-1")),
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
        texts.iter().any(|x| x.contains("创建") && x.contains("更新")),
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

/// 取链失败 → 错误页点名原因（spec: A failed chain request shows the
/// reason —— 绝不伪装空内容）。
#[gpui_kit::test]
fn chain_viewer_shows_error_page_on_failed_fetch(cx: &mut TestAppContext) {
    let detail = test_detail(); // missive 服务缺位
    let (handle, view) = open_chain_panel(cx, 7, detail.clone());
    detail.open_missive(7);
    assert!(
        wait_chain_state(cx, &detail, 7, |s| matches!(
            s,
            EntryState::Failed { .. }
        )),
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
#[gpui_kit::test]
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
        wait_chain_state(cx, &detail, ids.head, |s| matches!(
            s,
            EntryState::Ready
        )),
        "链落地"
    );
    let _ = render_texts(handle, &view, cx);
    let landed = cx.update(|cx| view.read(cx).title.clone());
    assert_eq!(landed.as_ref(), "链头标题", "标题 = 链头标题");
}

