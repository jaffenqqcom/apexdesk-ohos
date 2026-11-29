# 关窗不确认：点关闭、Ctrl+Q、File > Exit 直接退出，未保存的内容丢失

## 问题描述

在鸿蒙上，点自绘标题栏的关闭按钮、按 Ctrl+Q、走 File > Exit 关闭程序时，程序立刻退出，不弹「是否保存」，改了没存的标签页直接丢失。

## 问题表现

- 改一个文档不保存，点关闭按钮 → 进程结束，内容没了。
- 同样操作在桌面版会弹保存提示。

## 问题原因

`ViewportCommand::Close` 在 OHOS 后端被当成命令直接执行：

```rust
if viewport.commands.contains(&egui::ViewportCommand::Close) {
    self.shutdown();
    return;
}
```

桌面上的语义不是这样：winit 的 `window.close()` 只是发一个 `CloseRequested` 事件，下一帧以 `RawInput` 的 `ViewportEvent::Close` 交给程序；程序可以用 `ViewportCommand::CancelClose` 否决，eframe 只在没被否决时才真正关窗。

`crates/apex-app/src/app.rs` 的保存提示正是挂在 `i.viewport().close_requested()` 上，而 OHOS 后端从不产生这个事件——那段逻辑永远不会执行。

## 解决方案

把命令改成一个请求，按桌面语义走两帧：

- 后端记下 `close_requested`，下一帧在 `ViewportInfo` 里推一个 `ViewportEvent::Close`，并请求重绘。
- 程序跑完后看这一帧的 `viewport_output`：有 `CancelClose` 就清掉标记；没有就 `shutdown()`。

这样点关闭按钮、Ctrl+Q、File > Exit 都会先经过 Workbook_BeforeClose 和未保存提示，和桌面一致。

## 验证

设备日志：

```
[apex-ohos] the program asked to close; asking it to confirm
[apex-ohos] the program cancelled the close
```

改过内容后关闭按钮被拦下并弹出保存提示，用户确认行为正常。
