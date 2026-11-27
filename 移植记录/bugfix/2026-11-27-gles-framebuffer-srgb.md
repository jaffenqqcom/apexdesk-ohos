# 每帧两条 GLES 错误：glDrawTexsOES / glDepthMask 的 cap 不被接受

## 问题描述

切到 wgpu（GLES 后端）后，设备日志里每一帧都有两条 error：

```
GLES: [API/Error] ID 50 : Error:glDrawTexsOES::<cap> is not one of the accepted values
GLES: [API/Error] ID 50 : Error:glDepthMask::<cap> is not one of the accepted values
```

## 问题表现

- 帧率越高，日志越多；空闲时降到 20 fps 仍然每秒 40 条。
- 截图与界面看起来正常，颜色、文字都没有肉眼可见的异常。
- 错误里的函数名指向 `glDrawTexsOES` 和 `glDepthMask`，但 wgpu-hal 的源码里根本没有调用 `glDrawTexsOES`。

## 问题原因

两条线索合起来才定位：

1. `glDrawTexsOES` 属于 `GL_OES_draw_texture`，只对 **GL ES 1.x** 有效；`glDepthMask` 在 GLES 3.x 完全合法。两个函数被报错，说明驱动把错误挂在了「上一个调用的函数名」上，函数名不可信。
2. 真正的信息是 `<cap> is not one of the accepted values`：这是 `glEnable`/`glDisable` 收到非法 capability 时的报错，不是 draw 调用本身。

在 wgpu-hal 的 GLES 后端里，每帧 begin/end render pass 都会做：

```rust
if !matches!(inner.srgb_kind, SrgbFrameBufferKind::None) {
    unsafe { gl.enable(glow::FRAMEBUFFER_SRGB) }
}
```

`GL_FRAMEBUFFER_SRGB` 是**桌面 OpenGL** 的能力，不在 GL ES 3.x 的合法 cap 列表里。Maleoon 驱动按规范拒绝，并把错误记录到当前绑定的其它入口名下，于是出现了那两个风马牛不相及的函数名。

## 解决方案

在 `vendor/wgpu-hal/src/gles/egl.rs` 的三处 `FRAMEBUFFER_SRGB` 调用上补「非嵌入式 GL」判断：

```rust
// begin pass
if !matches!(inner.srgb_kind, SrgbFrameBufferKind::None) && !gl.version().is_embedded {
    unsafe { gl.enable(glow::FRAMEBUFFER_SRGB) }
}
// blit 前后的一对 disable/enable 同理
```

为什么这样选：

- **不改 wgpu 的颜色管理**：GLES 的 sRGB 由表面/附件格式（`Rgba8UnormSrgb`）决定，本来就不需要这个 cap。跳过调用不改变任何渲染结果，只是不再发一条非法指令。
- **用 `gl.version().is_embedded` 而不是 `cfg(target_env = "ohos")`**：vendored 的 wgpu-hal 是第三方 crate，加平台门控会让补丁与上游语义绑死；按「是不是 GL ES」判断才是这个调用本身的约束，对 Android/K210 等同样正确。
- **patch 整个 crate**：`[patch.crates-io]` 只能替换整个 crate，不能单文件。所以 `vendor/wgpu-hal` 是完整源码（2.4 MB、85 个文件），与上游的实际差异只有这一个文件的三行。

## 修改文件

- `vendor/wgpu-hal/src/gles/egl.rs`：三处 `FRAMEBUFFER_SRGB` 调用补 `&& !gl.version().is_embedded`，第一处附注释说明原因。
- `Cargo.toml`：`[patch.crates-io]` 增加 `wgpu-hal = { path = "vendor/wgpu-hal" }`。

## 验证

- `./packaging/ohos/build.sh`：通过。
- 设备侧同 pid 过滤 `hdc hilog`：`accepted values` 相关记录 0 条，连续观察多分钟不再出现。
- 界面颜色与打补丁前一致（用户确认正常），没有变暗或偏色。

## 已知限制

- 依赖 vendored crate，升级 wgpu 时要重新对齐这三处。
- 上游若已修复，应删掉 `vendor/wgpu-hal` 与 `[patch.crates-io]` 条目，回到 crates.io 版本。
- 同一问题在其它 GL ES 设备（Android、嵌入式）上同样存在，本补丁对它们是通用的。
