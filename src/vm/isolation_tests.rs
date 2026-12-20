//! 每域 Entity 薄壳的**退役陈列**（task 1.5, design D4a；change
//! vm-view-restructure 4.1：陈列消解，本文件随钉法叙事归位 `vm/`
//! 测试面）。
//!
//! 本模块曾承载 `SessionsModel`（sessions 域实体壳 + `apply`/`Changed`
//! 翻转才 `notify` 机制）。change workspace-kameo-migration 起 `workspace`
//! 态住 actor、asset/lua/cpp/missive 壳相继退役；change
//! **agent-sessions-kameo-migration** D1 后最后一个实体壳
//! `SessionsModel` 随 sessions 域 actor 化退役 —— 状态住
//! `agent_subsystem::vm::SessionsVM` actor，`Domains.sessions` 是
//! 两态合一的 handle。
//!
//! spec 场景 "An unrelated domain flip does not wake a domain" 的钉法
//! 随之换代（例外记 tasks 5.1）：实体订阅链的"只醒本域"由 **actor 隔离
//! + 版本门**结构性兑现（各域独立信箱/独立版本，无共享唤醒路径），断言
//! 迁本文件测试。

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use app_core::vocab::{SessionId, SessionInfo, SessionStatus, SessionView};

    fn view(ids: &[u64]) -> SessionView {
        SessionView {
            sessions: ids
                .iter()
                .map(|n| SessionInfo {
                    id: SessionId(*n),
                    name: format!("pi-{n}"),
                    display_name: None,
                    location: agent_subsystem::contract::SessionLocation::from_working_dir(
                        std::path::PathBuf::from("/ws"),
                    ),
                    status: SessionStatus::Running,
                    busy: false,
                })
                .collect::<Vec<_>>()
                .into(),
            active: None,
        }
    }

    fn wait_version(v: u64, now: impl Fn() -> u64, what: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while now() == v {
            assert!(Instant::now() < deadline, "{what} 版本未翻转");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// spec 场景 "An unrelated domain flip does not wake a domain"（改代钉，
    /// change agent-sessions-kameo-migration 5.1 例外）：sessions 实体壳
    /// 退役后，"只醒本域"由 actor 隔离 + 版本门兑现 —— 断言两侧版本只随
    /// 本域命令翻转、互不牵动；无命令零翻转（旧"空批次不 notify"的
    /// actor 等价：无消息即无事件）。
    #[test]
    fn unrelated_domain_flip_does_not_wake_a_domain() {
        let ses = agent_subsystem::vm::SessionsDomain::spawn(None);
        let ws = workspace_subsystem::vm::WorkspaceDomain::spawn(None, None);
        // 首版快照由 on_start 异步发布 —— 落定后再取基线 (否则把自家的
        // 首发误判成"跨域牵动")
        let deadline = Instant::now() + Duration::from_secs(5);
        while ses.version() == 0 || ws.version() == 0 {
            assert!(Instant::now() < deadline, "首版快照未发布");
            std::thread::sleep(Duration::from_millis(5));
        }
        let (s0, w0) = (ses.version(), ws.version());

        // sessions 翻转 → 只动 sessions 版本
        assert!(ses.set_sessions_for_test(view(&[7])));
        wait_version(s0, || ses.version(), "sessions");
        assert_eq!(ws.version(), w0, "sessions 域翻转不得动 workspace 版本");

        // workspace 翻转 → 只动 workspace 版本 (sessions 不醒)
        let s1 = ses.version();
        assert!(ws.set_sessions_for_test(view(&[8])));
        wait_version(w0, || ws.version(), "workspace");
        // sessions 侧除首翻外不再动 (投影注入只落 workspace)
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(
            ses.version(),
            s1,
            "workspace 域翻转不得动 sessions 版本"
        );

        // 幂等侧: 无命令零翻转
        let (s2, w2) = (ses.version(), ws.version());
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(ses.version(), s2, "无命令不翻转 (sessions)");
        assert_eq!(ws.version(), w2, "无命令不翻转 (workspace)");
    }
}
