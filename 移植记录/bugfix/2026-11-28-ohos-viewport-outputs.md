# 四个 egui 出口没接：全屏、截图、打开链接、复制图片

## 问题描述

egui 的后端契约里，程序只能通过 `PlatformOutput` / `ViewportOutput` 请求平台做事。OHOS 后端只接了最小化、最大化、粘贴、复制的文本，其余请求被静默丢弃：全屏（F11）、截图、打开链接、复制图片都不生效。

## 问题表现

- F11 / 视图 > 全屏：窗口没有任何变化。
- 表格里复制图表或图片：剪贴板里没有图。
- 程序请求打开外部链接：什么都没有发生（程序自己走 `open_external` 的路径是通的，走 egui 命令的没有）。
- 程序请求截图：永远拿不到图。

## 问题原因

`vendor/eframe/src/ohos/mod.rs` 的 `run_frame` 里，`platform_output.commands` 只匹配了 `CopyText`，`viewport_output` 只匹配了 `Minimized` / `Maximized` / `RequestPaste` / `Close`。其余变体落到 `_ => {}` 被丢掉。

## 解决方案

- **打开链接**：`OutputCommand::OpenUrl` 交给 url 插件（`UrlExt::open_url`）。桥在 UI 线程应答，直接在帧线程等待会冻屏，所以起一个线程跑，和程序自己的 `open_external` 同法。
- **复制图片**：`OutputCommand::CopyImage` 拿到的是 `ColorImage`，剪贴板的图片记录要的是编码后的字节，所以先编成 PNG（`png` crate），再整体写进 `ClipboardContent.images`。
- **截图**：`ViewportCommand::Screenshot` 必须在交换缓冲之前读，glow 分支里 `gl.read_pixels` + 逐行翻转（OpenGL 行序自下而上），推 `Event::Screenshot`。wgpu 分支暂未实现，只记一条 warn。
- **全屏**：`ViewportCommand::Fullscreen` 交给能力层新加的端口 `set_window_fullscreen_action`；每一帧把能力层回读的全屏状态填进 `ViewportInfo.fullscreen`，程序据此收起自己的窗口按钮。

## 平台限制（全屏）

这台 2in1 的窗口服务拒绝了两条系统级全屏路径：

```
E WMSImms: OnSetImmersiveModeEnabledState: id:178 device not support
E WMSImms: OnSetWindowLayoutFullScreen device not support
```

`maximize(ENTER_IMMERSIVE…)` 内部走的正是这两条，同样无效。所以应用无法隐藏底部 Dock 和状态栏；F11 现在能做到的是「窗口最大化 + 程序收到 fullscreen=true」。实测在这台设备上界面没有可见变化（应用自绘标题栏的窗口按钮在全屏时本应消失，未观察到），已按「保持现状」保留接线，不再深挖。

## 验证

- 复制图片、打开链接：设备实测通过。
- 截图：实现只覆盖 glow 后端，没有触发路径，未实测。
- 全屏：命令与状态回填均已接通，设备上无可见效果（见上）。
