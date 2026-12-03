//! embed-terminal 探针迁位 (task 4.5, D2): GUI 侧 sink 句柄的跨线程约束
//! 由 `SinkRef` 承载 (Send + Sync + 'static 是 `Payload::Typed` 前提);
//! kameo 类型名不再泄漏进主 crate, 故在主包 tests/ 里的旧探针作废。

use view_model_layer::types::agent::pairing::TerminalSink;
use view_model_layer::SinkRef;

fn assert_send_sync_static<T: Send + Sync + 'static>() {}

#[test]
fn sink_handle_is_send_sync_static() {
    // 底层 actor 载荷类型仍是 TerminalSink (服务侧登记面)
    assert_send_sync_static::<TerminalSink>();
    // 门面柄满足跨线程约束 (S2 表内 Clone/Drop 驱动 actor 自停)
    assert_send_sync_static::<SinkRef>();
    let s = TerminalSink {
        session_id: "sess-probe".to_string(),
    };
    assert_eq!(s.session_id, "sess-probe");
}
