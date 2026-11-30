//! embed-gpui-agent-terminal task 2.2：GUI 侧可命名
//! `agent_service::pairing::TerminalSink`——attach ask payload 的类型面
//! （design D4：`attach ask {id, ActorRef<TerminalSink>}`，GUI spawn、
//! 服务侧登记）。编译探针；spawn/attach 实跑在 task 2.4 的 GUI 流程。

/// GUI（root crate）能命名该类型且满足跨线程传递约束
/// （`ActorRef<TerminalSink>` 进 `Payload::Typed` 的前提之一）。
#[test]
fn gui_side_can_name_terminal_sink() {
    use agent_service::pairing::TerminalSink;

    fn assert_send_sync<T: Send + Sync + 'static>() {}
    assert_send_sync::<TerminalSink>();

    // 字段面（attach ask 构造时用）
    let sink = TerminalSink {
        session_id: "sess-probe".to_string(),
    };
    assert_eq!(sink.session_id, "sess-probe");
}
