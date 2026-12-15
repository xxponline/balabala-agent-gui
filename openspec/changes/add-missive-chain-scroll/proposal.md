# Proposal

## Why

MissiveChainView（书信链 viewer）的内容区没有滚动能力：当链成员较多或
成员内容（正文、问题表单、回答框）超出面板高度时，超出部分被直接裁掉，
用户无法滚动查看，也无法触达链尾的回答/提交控件。

## What Changes

- 书信链 viewer 的 Ready 链体变为可滚动容器：内容超出面板高度时出现
  滚动条，滚轮/触控板可上下滚动查看全部链成员与链尾回答区。
- 滚动范围是整条链体整体（含分割线、回答框、问题表单），滚动不改变
  任何显示内容与交互行为；Loading / Failed 两态不受影响。

## Capabilities

### New Capabilities

- （无）

### Modified Capabilities

- `detail-content`: 新增一条链 viewer 的可见性要求 —— 超出面板高度的
  链内容 SHALL 可滚动查看（当前 spec 无任何滚动相关要求）。

## Impact

- 代码：`crates/detail-content/src/view/missive/mod.rs`（`Render for
  MissiveChainView` 的 Ready 分支链体容器样式；参照
  `crates/missive-service/src/view/panel.rs` 中 `missives-list` 既有的
  `flex_1 + min_h(px(0.)) + overflow_y_scroll` 模式）。
- 测试：`src/view/shell/missives_tests.rs`、
  `crates/detail-content/src/view/tests.rs` 中书信链相关用例可能需补
  滚动断言。
- 无 API / 数据 / 域模型变更；text、markdown viewer 不受影响。
