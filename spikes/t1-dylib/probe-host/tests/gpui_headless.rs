use std::sync::atomic::Ordering;

// `#[gpui_kit::test]` expands to paths rooted at `gpui::...`; alias the
// re-exported facade crate to `gpui` so the macro works without a direct
// dependency on gpui-kit/gpui (which would statically duplicate gpui state).
use probe_core_ui::gpui_kit as gpui;
use probe_core_ui::gpui_kit;
use probe_core_ui::gpui_kit::test::TestWindowExt as _;
use probe_core_ui::gpui_kit::{TestAppContext, Window};
use probe_core::PANEL_RENDER_COUNT;
use probe_host::{LoadedHost, open_headless_probe, test_plugin_path};

#[probe_core_ui::gpui_kit::test]
fn headless_plugin_panel_renders_events_and_focus(cx: &mut TestAppContext) {
    let host = LoadedHost::load(&test_plugin_path()).expect("load plugin");
    let factory = host.panel_factory().expect("panel factory");
    let renders_before = PANEL_RENDER_COUNT.load(Ordering::SeqCst);
    let hits_before = host.settings.hits();

    let (handle, _root, built) = open_headless_probe(cx, &factory, "headless");
    cx.run_until_parked();

    let texts = handle
        .update(cx, |_, window: &mut Window, cx| {
            window.render_frame(cx);
            gpui_kit::base::test_support::texts(window)
                .iter()
                .map(|t| t.text().to_string())
                .collect::<Vec<_>>()
        })
        .expect("update window");
    assert!(
        texts
            .iter()
            .any(|t| t.contains("PROBE_PANEL_BODY title=Probe: headless")),
        "plugin panel text missing, texts={texts:?}"
    );
    assert!(
        PANEL_RENDER_COUNT.load(Ordering::SeqCst) > renders_before,
        "plugin render counter did not advance"
    );

    let focus_handle = cx.update(|cx| built.view.focus_handle(cx));
    let focused = handle
        .update(cx, |_, window, cx| {
            window.focus(&focus_handle, cx);
            focus_handle.is_focused(window)
        })
        .expect("focus update");
    assert!(focused, "plugin panel focus handle did not take focus");

    let events = host.hooks.events_snapshot();
    assert!(
        events
            .iter()
            .any(|m| m.contains("panel_factory.build key=headless")),
        "panel build event missing: {events:?}"
    );
    assert!(
        host.hooks
            .ui_notifies_snapshot()
            .iter()
            .any(|m| m.contains("panel built headless")),
        "host ui notify missing"
    );
    assert!(
        host.settings.hits() > hits_before,
        "settings probe hit not shared"
    );
    println!(
        "HEADLESS OK: texts={:?} renders={} focused={} events={}",
        texts,
        PANEL_RENDER_COUNT.load(Ordering::SeqCst).saturating_sub(renders_before),
        focused,
        events.len()
    );
}
