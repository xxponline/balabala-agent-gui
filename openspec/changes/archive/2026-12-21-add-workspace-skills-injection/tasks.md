# Tasks

## 1. Core contract（端口 + 启动配方字段）

- [x] 1.1 `crates/core/src/contract/workspace.rs` 新增 `WorkspaceSkillsPort`（`fn skill_dirs(&self) -> PortFuture<Vec<PathBuf>>`）与 `WORKSPACE_SKILLS_KEY`；验证：`cargo test -p core` 通过，且 `crates/core/src/gates.rs` 门禁测试仍绿（契约面无 kameo/tokio/通道类型）
- [x] 1.2 `crates/core/src/contract/agent.rs` 的 `LaunchRecipe` 新增 `pub skill_dirs: Vec<PathBuf>`，`AgentTemplate::recipe()` 填 `Vec::new()`；验证：`cargo test -p core` 中模板/配方既有测试仍通过，构造点编译通过

## 2. Workspace 侧（回答 skill 目录）

- [x] 2.1 `WorkspaceService` 新增 `GetSkillDirs` 消息与 handler：读 `workspace_dir`，在 `spawn_blocking` 里 `read_dir` 工作区根，保留 `is_dir()` 且 `file_name().eq_ignore_ascii_case("skills")` 的条目，按文件名排序；未绑定/无命中返回空列表；验证：`crates/workspace-subsystem` 单测覆盖 大小写命中（`Skills`/`SKILLS`/`skills`）、无目录为空、未绑定为空、同名普通文件被忽略、多命中全返回且序稳定
- [x] 2.2 `WorkspaceSkillsAdapter` 实现 `WorkspaceSkillsPort`（actor 不可达折为空列表 + `warn!` 日志）；验证：adapter 单测/Actor 集成测试断言可达时返回路径、不可达时返回空列表不报错
- [x] 2.3 `workspace-subsystem/src/assembly.rs` 新增 `workspace.skills` 参与者（require `WORKSPACE_ACTOR_KEY`，provide `WORKSPACE_SKILLS_KEY`）并加入 `subsystems()` 列表；验证：`cargo test -p workspace-subsystem` 装配测试显示该端口可被 `Skeleton` 取到

## 3. Agent 侧（请求注入并落到 argv）

- [x] 3.1 `AgentService` 持有 `Option<Arc<dyn WorkspaceSkillsPort>>`（`spawn_service_with` 新增入参，测试直构可为 `None`）；`AgentActorSubsystem::declare` 加 `ctx.require(WORKSPACE_SKILLS_KEY)` 并注入端口；验证：`cargo test -p agent-subsystem` 既有装配/服务测试通过，新增测试断言 actor 装配声明了该依赖
- [x] 3.2 `Message<Create>::handle`（async）先 await `skill_dirs()`（`None`/失败 → 空列表并 `warn!`），再把结果传入 `core_create(root, template_id, location, skill_dirs)`；`core_create` 将 `skill_dirs` 写入 `recipe.skill_dirs`；验证：服务单测断言工厂收到的 `LaunchOpts.recipe.skill_dirs` 等于 stub 端口返回值、端口失败/缺位时为空且建会话仍成功
- [x] 3.3 `rpc_io::launch_tail` 在 `--tools`/`--no-builtin-tools` 之后、`--system-prompt` 之前按顺序追加 `--skill <dir>`（每目录一次）；验证：`crates/agent-subsystem/tests/bridge_injection.rs` 新增用例断言 有 skills 时 argv 含 `--skill <dir>`、无 skills 时不含 `--skill`、既有 `--tools`/`--system-prompt`/信任旗标与"第一个 `-e` 是桥"断言不受影响

## 4. 集成校验

- [x] 4.1 宿主装配（`src/vm/assembly.rs`）与新 `agent` → `workspace.skills` 边的声明顺序对齐；验证：`cargo test --workspace`（或受影响的 `cargo test -p balabala-agent-gui` 装配/隔离测试）全绿，`Skeleton::validate` 无缺序报错
- [x] 4.2 依赖与规范校验：`scripts/dep-gate.sh` 通过（agent 仍不 via normal 边依赖 workspace crate），`openspec validate add-workspace-skills-injection --strict` 通过
