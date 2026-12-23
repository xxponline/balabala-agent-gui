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

## 面板（右槽第三张签）

以服务器为中心：每行显示名称、连接状态、模式、工具数、租约持有者与勾选
模板；右键服务器行 → 切换模板勾选 / 授予或取消某会话租约（独占授予 = 直接
转交）/ 重连。`View > MCP` 打开或聚焦。

## 原生 MCP 关闭

`launch_tail` 每次启动恒传 `--no-mcp`；用户级 `~/.pi/agent/mcp.json` 与项目
`.pi/mcp.json` 保持原样且不生效。`pi-shell-rs` 桥已放开 `mcp__` 注入前缀
（宿主持有该命名空间）；非 MCP 来源冒用 `mcp__` 的注入名仍在宿主侧被拒。
