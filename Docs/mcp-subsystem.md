# MCP 子系统

独立 crate `crates/mcp-subsystem`（change `add-mcp-subsystem`），沿用
Service / VM / View 三分结构，按 `export_plugin!` + `assembly::subsystems()`
装配（参与者：`mcp.actor` / `mcp.service` / `mcp.vm` / `mcp.panel`）。

## 配置（`<workspace>/.balabala.mcp.json`）

服务单一写者；版本信封经 `app_core::config`（`version: 1`）。缺失 / 坏
JSON / 版本不符 / 校验失败 → 空服务器列表，不阻断启动。

示例（`config.rs` 文档示例测试按此解析校验）:

```json
{
  "version": 1,
  "value": {
    "servers": [
      {
        "id": "local",
        "name": "Local stdio server",
        "mode": "shared",
        "enabled": true,
        "templates": [0],
        "transport": {
          "type": "stdio",
          "command": "npx",
          "args": ["-y", "@modelcontextprotocol/server-everything"],
          "env": {},
          "cwd": null
        }
      },
      {
        "id": "remote",
        "name": "Remote HTTP server",
        "mode": "shared",
        "enabled": true,
        "templates": [0, 3],
        "transport": {
          "type": "streamable-http",
          "url": "http://127.0.0.1:8080/mcp",
          "headers": {}
        }
      },
      {
        "id": "blender",
        "name": "Blender",
        "mode": "exclusive",
        "enabled": true,
        "templates": [2],
        "transport": {
          "type": "blender-lab",
          "host": "127.0.0.1",
          "port": 9876,
          "connect_timeout_s": 10,
          "timeout_s": 600
        }
      }
    ]
  }
}
```

- `id`：小写 kebab、不含 `__`（进入工具名 `mcp__<id>__<tool>`）。
- `mode`：`shared`（无状态；attach 自动授予会话租约，可在面板取消/恢复）
  / `exclusive`（有状态；默认无租约，授予即从当前持有者直接转交）。
- `templates`：反向勾选的模板 id 列表（模板不含 MCP 字段）。改动只影响之后
  新建的会话。
- 凭据（`env` / `headers`）v1 直接写在点前缀文件中（资产树不可见）。

## 传输

| type | 协议 | 说明 |
| --- | --- | --- |
| `stdio` | MCP JSON-RPC（行分隔） | 子进程 stdin/stdout，`initialize` → `tools/list` → `tools/call`；子进程随适配器回收 |
| `streamable-http` | MCP JSON-RPC POST | 最小 HTTP/1.1 客户端（v1 仅 `http://`），支持 JSON 与 `text/event-stream` 响应、`Mcp-Session-Id` |
| `blender-lab` | Blender lab 插件裸 TCP（JSON + `\0`） | 每条请求新连接；暴露 `execute_code` / `get_scene_info` / `list_objects` / `get_object_info` 四条工具，无需外部桥接脚本 |

## 可见性 / 租约 / 闸门

- **可见性**（按会话固定）：建会话时 `AgentService` 调
  `McpServicePort::attach_session(session, template)`，返回反向勾选该模板的
  服务器工具声明；工具名进 `--tools` 允许列表（独立于模板开关）并进桥清单。
- **可用性**（调用时）：`call_tool` 前检查「会话仍登记 + 持有租约」。无租约
  → 模型收到 `is_error` 文案（`No lease ... ask the user to grant access in
  the MCP panel`）；被剥夺 → `... was revoked ...`；拒绝不触达上游。
- 在途调用不因撤销中止（闸门只在开始检查一次）。
- 关闭会话自动释放其全部租约；`shared` 会话集合、`exclusive` 单持有者。

## 设置面板（中槽 `mcp`）

change `add-mcp-settings-panel`：服务器配置在设置面板里编辑，不再是手写
JSON 一条路。

- **入口**：`View > Settings… > MCP`，或右槽 MCP 面板空白区（含空态）右键
  `MCP Settings…`。注册进 service-config 注册表（`id: "mcp"`、`title: "MCP"`），
  两条入口开的是同一张中槽签（重开聚焦既有签）。
- **服务器列表**：增 / 删 / 选行编辑。`id` 只在新建时可填（小写 kebab、无
  `__`、不与已有重名）；编辑态 `id` 只读。`name`、`mode`、`enabled`、协议
  适配器（三种传输 = 三种字段组：stdio `command`/`args`/`env`/`cwd`、
  streamable-http `url`/`headers`、blender-lab `host`/`port`/
  `connect_timeout_s`/`timeout_s`）与模板反向勾选都在一张表单里。`args`
  每行一条；`env`/`headers` 每行 `KEY=VALUE`（坏行 → 行内错误，不静默丢）。
  编辑模板勾选即时发 `set_templates`；草稿（含模板）随 `save_server` 一起
  落盘。
- **校验**：面板行内预检（id 形状 / 重名 / 必填 / `KEY=VALUE`）→ 服务端
  `save_server`/`remove_server` 复核；服务回执的 `Err` 进同一个行内槽。
- **Connect Check**：对表单里的传输草稿试连，成功显示 `connected · N tools`，
  失败显示原因。**不落盘、不改任何服务器状态与租约、不阻塞其他 MCP 操作**
  （连接工作走阻塞池）；面板按探测序号丢弃过期回执。
- **删除**：面板内二段确认（`delete` → `confirm delete` / `cancel`）。
- **契约**：`McpTransportConfig`（原 `config::TransportConfig` 上移契约，
  JSON 形状不变）、`McpServerDraft`、`ProbeReport`、`ServerState::Connecting`；
  `McpServicePort`/`McpVm` 新增 ask 形 `save_server`/`remove_server`/
  `probe_transport`。`McpServerView` 带 `transport_config` 供表单预填。

## 连接状态

`disabled` / `connecting` / `connected` / `failed: <原因>`。

- 连接（`bind_workspace` 的 enabled 服务器、`save_server` 换传输或重新启用、
  `set_enabled(true)`、`reconnect`）异步执行：先置 `connecting` 并发布，
  `create_adapter` + `list_tools` 交给阻塞池，结果回投 actor 信箱。
- **竞态守卫**：每服务器一个连接代数（`connect_gen`），回投结果代数不符、
  服务器已删除或已禁用一律丢弃（迟到结果不得覆盖新编辑）；禁用会推进代数
  并清租约。
- `connecting` 期间的 `call_tool` 被拒（文案点名 connecting），不触达上游。
- 编辑保留租约；换传输丢弃旧适配器/工具；删除服务器连带其租约。

## 面板（右槽第三张签）

以服务器为中心：每行显示名称、连接状态、模式、工具数、租约持有者与当前
勾选模板（只读展示）；右键服务器行 → 授予或取消某会话租约（独占授予 = 直接
转交）/ 重连；右键面板空白区（含空态）→ `MCP Settings…` 打开中槽设置面板。
模板勾选与增删改在设置面板里。`View > MCP` 打开或聚焦。

## 原生 MCP 关闭

`launch_tail` 每次启动恒传 `--no-mcp`；用户级 `~/.pi/agent/mcp.json` 与项目
`.pi/mcp.json` 保持原样且不生效。`pi-shell-rs` 桥已放开 `mcp__` 注入前缀
（宿主持有该命名空间）；非 MCP 来源冒用 `mcp__` 的注入名仍在宿主侧被拒。
