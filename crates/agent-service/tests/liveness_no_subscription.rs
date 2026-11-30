//! embed-gpui-agent-terminal task 2.6：服务不订阅数据面（design D6）。
//!
//! 数据面订阅唯一入口 = 组件 `from_parts` 自订阅（GUI 侧，上游实现）；
//! 服务侧只读 `liveness()` 三原子位推三态徽章 —— 本测试钉死两半：
//!
//! 1. **源码红线**：agent-service 源码零 `subscribe`/`take_events`/`Subscribe`
//!    痕迹（服务无任何订阅代码路径）；
//! 2. **运行时**：`spawn` 即废弃上游主订阅接收端 —— `events()` 槽位为空
//!    （panic 为证），服务不持任何数据面接收端（无第二订阅方）。
//!
//! 上游订阅方计数观测口（`SubscriberCount`）为 `cfg(test)`，依赖方不可
//! 用 ——故以源码红线 + 槽位空探针代偿。

use std::fs;
use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use agent_service::rpc_io::RpcSessionIo;

/// 源码红线：agent-service src 内禁止出现的订阅面 token。
const BANNED: &[&str] = &[".subscribe(", "take_events(", "Subscribe"];

/// task 2.6 验证：agent-service 源码零订阅调用 —— 服务不订阅数据面。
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
    let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("pi-rpc-liveness-{unique}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let stub = write_stub(&dir);

    let io = RpcSessionIo::spawn_with_bin(stub.to_str().unwrap(), &dir).expect("spawn 应成功");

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

/// 假 pi：对每个 JSON 行回 success（探活 get_state 亦过）。
fn write_stub(dir: &Path) -> PathBuf {
    let script = "#!/bin/sh\nwhile IFS= read -r line; do\n  id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\"\\([^\"]*\\)\".*/\\1/p')\n  printf '{\"type\":\"response\",\"id\":\"%s\",\"success\":true,\"data\":{}}\\n' \"$id\"\ndone\n";
    let path = dir.join("fake-pi.sh");
    let mut f = fs::File::create(&path).unwrap();
    f.write_all(script.as_bytes()).unwrap();
    drop(f);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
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
