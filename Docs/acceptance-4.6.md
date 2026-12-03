# 4.6 全链路手动验收 — introduce-view-model-layer(对齐制)

> 跑法:**仓库根目录** `cargo run`(debug,带 debug 控制台镜像)或
> `cargo run --release`(贴近用户形态)。跑完执行
> `scripts/acceptance-check.sh` 做日志自动体检。
>
> 本清单逐条对准本次迁移改动的面(对齐制 / LoadState / attach 状态机 /
> D22 焦点 / 签族账本)。**标注【旧账】的条目是规划期已登记的既有行为,
> 不算回归,请勿现场修。**

## A 启动关卡(launcher, 2.9/D17)

- [ ] 直接启动 → **只有 Launcher 窗**(主窗未开),历史列表 MRU 序。
- [ ] 仓库根存在 legacy `.workspaces.json` 时:首次启动条目已播种进列表;
      文件本身**未被改写**(mtime/内容不变)。
- [ ] 选一个普通空目录 → 弹"创建新工作区?" → 确认 → 主窗开、空工作区;
      取消 → 留在 Launcher,零文件落盘。
- [ ] 选一个 marker 损坏的目录 → **就地红字报错、不退出、不交棒**。
- [ ] 不选任何东西直接关 Launcher 窗 → 进程退出(LastWindowClosed)。
- [ ] 从历史选有效工作区 → 主窗开:左槽 solution 树、中槽 console 单签、
      右槽 资产+书信 两签。

## B 打开编排(LoadState, 2.8/D23)

- [ ] 打开合法工作区 → 树随装载出现,**无 5 秒卡顿/无空转弹框**
      (旧两轮询循环已删,由泵拍推进)。
- [ ] 打开一个 marker 合法但目录随即失效的路径(竞态:选中后删目录)
      → release: 错误框+退出(设计内 fatal 面);debug: 记录+不退出。
- [ ] 连续快速打开两个不同工作区 → **只落最后一次**,无半屏旧树。
- [ ] 打开一个 solutions 含死 path 的工作区 → 失败点名且**不留部分树**
      (旧树原样或空,不出现"一半项目")。

## C 签行为(账本+对齐, 3.3–3.9/D8/D19/D20/D22)

- [ ] add-solution → 中槽 console 后**尾插表单签**且自动聚焦到路径输入框
      —— 此刻直接敲键盘应进输入框。
- [ ] 创建成功 → 表单签**自关**;失败 → 签保留 + 行内错误。
- [ ] 同一入口重复触发(表单签已开) → 不产生第二签,聚焦既有签。
- [ ] View > Settings…、日志查看器、(debug 构建)各 debug section:
      单签语义、尾插位次、可关可重开。
- [ ] 资产树双击 `.rs` / `.lua` 开 viewer 签;`.md` 开渲染签,
      工具条按钮切 渲染/源码 两态。
- [ ] **关签重开**:点任一 viewer 签的 X → 签消失、焦点落相邻签;
      再双击同文件 → 全新签出现(账本摘除+重登记)。
- [ ] **连点两次 X(或程序关+手关竞态)** → 无害,不 panic。
- [ ] **拖拽换位**:把某签拖到组内其他位次 → 随后做任何事(开关别的签、
      主题切换、消息流刷屏、点书信签)**位次不得被系统搬回**。
- [ ] 拖签弹出成浮窗/换槽(库支持的话)→ 落定后一切正常。
- [ ] 中槽只剩 console 一签时无 tab 条(console title_bar=true 但单签
      简化 chrome 按库语义;重点是**内容可交互**)。

## D agent / attach(3.6/D7)

- [ ] 树上建 agent 会话 → console **换底成终端容器**,首帧输出到达;
      输入回显、IME 可用、滚动缓冲正常。
- [ ] 左树点另一会话(含后台运行中的) → 一步切换且**键盘焦点进终端**;
      后台会话输出不阻塞前台输入。
- [ ] 会话退出 → 该签屏随签走;再建会话 → 一切照常(对齐差集补挂)。
- [ ] 杀会话宿主进程(数据面断裂) → UI 不卡死,徽标/状态如实。
- [ ] 【旧账】先开若干 viewer 签,再**新建会话触发首次换底** →
      中槽被 `set_center` 换代,**此前的 viewer 签会消失**。规划决策 14
      已登记"只记录不修",不是本次回归;第二轮 attach(已换底)不清。

## E 主题(ThemePrefVM, 2.10/D16)

- [ ] View > Theme 切 Light/Dark → **全屏热切含终端会话**,会话不重启、
      scrollback 不丢、输入不接力中断。
- [ ] 钉住 Dark → 把 macOS 外观切浅色 → UI **不动**;回 Follow System →
      立刻同步系统。
- [ ] 退出重启 → 主题偏好保持(data_dir 下 `theme_preference.json`)。
- [ ] 钉住态下开关几个签(触发对齐) → 主题不回跳。

## F 右槽

- [ ] View > Missives → 右坞展开+书信签 active;关闭右坞 → 再开内容还在。
- [ ] 收/发书信(有 Lua/C++ 索引会话时看 debug 面板徽标) → 面板随更新。
- [ ] 书信处理链走完整流程(若已有配套服务) → 状态流转如实。

## G 键盘焦点专项(D22 —— 本次改动的头号行为面)

- [ ] 表单输入框打字中 → 让**另一会话持续输出**(触发 8ms burst 泵+对齐)
      → 光标**不跳走**、输入法不中断。
- [ ] 焦点在中槽某输入框 → 点右槽切签 → **焦点不被中槽抢回**
      (右槽回边只对账不交焦;这是修过的真坑,重点看)。
- [ ] 树(左槽)里点选 solution 行 → 中槽焦点保持可用(交回纪律同今)。

## H 收尾自动体检

跑完会话后执行:

```sh
scripts/acceptance-check.sh            # 扫最近日志
scripts/acceptance-check.sh --release  # 若跑的是 release 构建
```

检查:无 panic、无 double-lease;`window not found` / ERROR / WARN 列
⚠ 人工判断(见下"已知旧账")。

> **日志路径实况(2026-12-03 首次实跑校正)**:
> `ProjectDirs(qualifier="com.balabala", org="", app=…)` 在 macOS 解析为
> `~/Library/Application Support/com.balabala.balabala-agent-gui/logs`
> (org 为空 → 两段直接拼接, 不是 `com.balabala/<app>`);文件名
> `balabala-agent-gui_r<date>_<time>.log` + `…_rCURRENT.log`(非 `.jsonl`)。
> 脚本已按实况修正。

## 已知旧账(过检时看到不算回归)

| 现象 | 判据 |
|---|---|
| `handling active status change for window WindowId(..): window not found` (ERROR) | 既有债:15 个历史日志中 **28 处**命中,最早 2026-11-29(本程之前)。成因见 `src/launcher/mod.rs` `handoff()` 注释(Launcher 失活平台事件与摘窗竞态),已有 32ms 延后兜底但仍偶发,上游 `log_err` 非致命。 |
| 控制台/日志被 `[kameo] actor.handle_message` INFO 淹没 | 既有债:数据面 actor 的逐消息 trace 走 INFO,单次启动 ~1200 行。**非本次改动**,不修(改级别属行为变更),挂 `Docs/pending-decisions.md`。 |

## 判定

全部勾完且 H 干净 → 4.6 过检,回来勾 tasks.md 并进入 5.1–5.5
(推迟批次:宿主缝 Entity 句柄注入 + BusHealthVM 脏门)。
任何一条不符 → 把现象 + `acceptance-check.sh` 输出带回来,按条目归因
(清单旁注了每面对应的提交/机制,回滚锚点充足:第 3 段起每段都有提交)。
