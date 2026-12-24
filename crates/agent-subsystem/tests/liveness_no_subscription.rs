//! embed-gpui-agent-terminal task 2.6：服务不订阅数据面（design D6）。
//!
//! 数据面订阅唯一入口 = 组件 `from_parts` 自订阅（GUI 侧，上游实现）；
//! 服务侧只读 `liveness()` 三原子位推三态徽章 —— 本测试钉死两半：
//!
//! 1. **源码红线**：agent-subsystem 源码零 `subscribe`/`take_events`/`Subscribe`
//!    痕迹（服务无任何订阅代码路径）；
//! 2. **运行时**：`spawn` 即废弃上游主订阅接收端 —— `events()` 槽位为空
//!    （panic 为证），服务不持任何数据面接收端（无第二订阅方）。
//!
//! 上游订阅方计数观测口（`SubscriberCount`）为 `cfg(test)`，依赖方不可
//! 用 ——故以源码红线 + 槽位空探针代偿。

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use agent_subsystem::rpc_io::RpcSessionIo;
use agent_subsystem::template::default_template;

/// 源码红线：agent-subsystem src 内禁止出现的订阅面 token。
const BANNED: &[&str] = &[".subscribe(", "take_events(", "Subscribe"];

/// task 2.6 验证：agent-subsystem 源码零订阅调用 —— 服务不订阅数据面。
#[test]
fn service_source_never_subscribes_data_plane() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut hits = Vec::new();
    scan(&src, &mut hits);
    assert!(
        hits.is_empty(),
        "服务侧出现数据面订阅痕迹 (design D6: 订阅只归组件): {hits:?}"
    );
}

/// task 2.6 验证：spawn 即废弃主订阅 —— 服务不持数据面接收端（无第二
/// 订阅方）；接收端槽位已空（`events()` panic 为证）。
#[test]
fn spawn_discards_primary_receiver() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("pi-rpc-liveness-{unique}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let stub = ensure_fake_pi();

    let io =
        RpcSessionIo::spawn_with_bin(stub.to_str().unwrap(), &dir, default_template().recipe())
            .expect("spawn 应成功");

    // 主订阅已废弃：events() 槽位空 → panic。即弃即证 —— 服务侧零
    // 数据面接收端，事件流只经组件自订阅消费（无第二订阅方）。
    // 本断言后不再触碰 io（panic 经 with_session 令 Mutex 中毒，Drop
    // 不加锁，安全）。
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        io.with_session(|s| {
            let _ = s.events();
        });
    }))
    .is_err();
    assert!(panicked, "spawn 后主订阅应已废弃 (events() 槽位空)");

    let _ = fs::remove_dir_all(&dir);
}

/// 跨平台假 pi（fix-nonmacos 返工漏网：本测试原带 POSIX `.sh` 夹具，
/// Windows spawn os error193）：rustc 按需编译根 crate 共享夹具
/// `tests/fixtures/fake_pi.rs`（与 balabala-agent-gui 测试同名产物共享
/// temp 缓存；basic 模式 = 行 JSON 回 success，liveness 探活可过）。
fn ensure_fake_pi() -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("fake_pi.rs");
    let mtime = fs::metadata(&src)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let exe = if cfg!(windows) { ".exe" } else { "" };
    let out = std::env::temp_dir().join(format!("balabala-fake-pi-{mtime}{exe}"));
    if out.exists() {
        return out;
    }
    let seq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp = std::env::temp_dir().join(format!(
        "balabala-fake-pi-{mtime}-{}-{seq}.tmp{exe}",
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
    let _ = fs::remove_file(tmp.with_extension("pdb"));
    match fs::rename(&tmp, &out) {
        Ok(_) => out,
        Err(_) if out.exists() => {
            let _ = fs::remove_file(&tmp);
            out
        }
        Err(_) => tmp,
    }
}

/// 递归扫 `.rs`：任一行含红线 token 即记 `文件:行: token`。
fn scan(dir: &Path, hits: &mut Vec<String>) {
    for entry in fs::read_dir(dir).expect("读 src 目录") {
        let path = entry.expect("目录项").path();
        if path.is_dir() {
            scan(&path, hits);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = fs::read_to_string(&path).expect("读源文件");
            for (i, line) in text.lines().enumerate() {
                for token in BANNED {
                    if line.contains(token) {
                        hits.push(format!("{}:{}: `{token}`", path.display(), i + 1));
                    }
                }
            }
        }
    }
}
