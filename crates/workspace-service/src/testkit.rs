//! crate 内单测 executor（`block_on`）—— change `retire-router-vml` 5.1：
//! 出站信封替身（`TestMessaging`/`test_ctx`/`ask_env`）随 service-core
//! 与 `Service` 适配壳退役；本文件只留测试用 executor（git 出口驱动）。

/// 测试用 executor：静态单 worker runtime（阻塞池独立），任何测试线程
/// 可 `block_on` —— 异步 git 出口需要 runtime 上下文（`spawn_blocking`），
/// 同步 `#[test]` 由此驱动它们（change solution-git-offload）。
pub(crate) fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("sol-svc-test")
            .build()
            .expect("test runtime")
    })
    .block_on(fut)
}
