# 选项里选 wgpu 后应用起不来

## 问题描述

选项 → 高级 → 渲染器选 wgpu，重启后应用要么立即退出，要么起来一个空窗口。glow（OpenGL ES）一直正常。

## 问题表现

- 第一次：启动即崩溃，日志里 `wgpu` 报
  `Requested was (3120, 1880), maximum extent for either dimension is 2048`。
- 后续几个版本：启动不崩，但窗口空白，只有 `wgpu ready` 之前的日志。
- glow 路径始终正常，说明 EGL 表面本身没问题。

## 问题原因

三处叠加：

1. **eframe 的鸿蒙实现只有 glow 一条路径**。`vendor/eframe/src/ohos/mod.rs` 在表面出现时只建 `GlContext` + `egui_glow::Painter`，`Renderer::Wgpu` 没有被处理，于是「选了 wgpu 但实际仍走 glow」或「什么都没建」。

2. **设备限制用错了默认值**。第一版按 WebGL2 的下限写 `wgpu::Limits::downlevel_webgl2_defaults()`，它把 `max_texture_dimension_2d` 限成 2048，而窗口是 3120×1880，`Surface::configure` 直接拒绝。

3. **wgpu 30 的 API 与旧范例不一致**：`InstanceDescriptor: Default` 不存在、`RequestAdapterOptions` 少了 `apply_limit_buckets`、`SurfaceConfiguration` 少了 `color_space`、`RenderPassColorAttachment` 少了 `depth_slice`、`RenderPassDescriptor` 少了 `multiview_mask`、`SurfaceTexture::present` 不存在（改由 `Queue::present`）、`RawDisplayHandle` 的变体叫 `Ohos` 而不是 `OhosNdk`、`on_uncaptured_error` 要 `Arc` 不要 `Box`。照抄旧范例必然编不过。

关键判断：**wgpu 30 的 GLES 后端支持鸿蒙**。`wgpu-hal/src/gles/egl.rs` 里能读到 `RawWindowHandle::OhosNdk` 与 `RawDisplayHandle::Ohos` 的分支，Vulkan 后端则没有鸿蒙 surface（只有 `ash::Entry::load_from("libvulkan.so")` 这种手动加载）。所以适配方向是 GLES，不是 Vulkan。

## 解决方案

新增 `vendor/eframe/src/ohos/wgpu_backend.rs`，用 wgpu 的 GL 后端在同一块 XComponent 原生窗口上建表面：

```rust
let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
descriptor.backends = wgpu::Backends::GL;
let instance = wgpu::Instance::new(descriptor);
let surface: wgpu::Surface<'static> = unsafe {
    instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(RawDisplayHandle::Ohos(OhosDisplayHandle::new())),
        raw_window_handle: RawWindowHandle::OhosNdk(OhosNdkWindowHandle::new(native_window)),
    })
}?;
```

要点：

- **限制用 `adapter.limits()`**，不要 `downlevel_webgl2_defaults()`。Maleoon 916B 报告的上限高于 2048，按它自己说的来才配得出 3120×1880 的表面。
- **选 sRGB 格式**：`caps.formats` 里优先 `is_srgb()`，没有才取第一个。egui 的颜色是线性空间算的，走非 sRGB 表面会让整体偏暗/偏亮。
- **`desired_maximum_frame_latency = 2`**、`PresentMode::Fifo`：与上游 eframe 的 wgpu 集成一致，表面只有一个渲染附件，不需要额外同步。
- **`on_uncaptured_error` 记 error 不 panic**：验证错误不该把整个程序带走，glow 还能兜底。
- **表面拿不到帧时 `delta.clear()` 后返回**：不 `clear` 会被 `TexturesDelta` 的 Drop 断言拦住；清掉的纹理这一帧缺失，下帧 egui 会重新生成。
- **失败回退 glow**：`WgpuBackend::new` 返回 `Err` 时 runner 继续走原来的 `GlContext` 分支，用户不会看到空窗口。

runner 侧把两套路径收进同一处：`session_ready()` 抽出来（帧回调、IME 会话、第一帧），两条后端各自建好后都调它；`run_frame` 里按 `self.wgpu` 是否存有选择画法，`Frame { gl: self.glow.clone() }` 在 wgpu 下为 `None`（应用只在 `on_exit` 用它，没有影响）。

配套：`crate::options` 在鸿蒙上传入 `prefs.gpu_high` 作为 wgpu 的电源偏好，与桌面平台一致。

## 修改文件

- `vendor/eframe/src/ohos/wgpu_backend.rs`（新增）：实例、表面、设备、`egui_wgpu::Renderer`、绘制与 `present`。
- `vendor/eframe/src/ohos/mod.rs`：`NativeOptions::high_performance_gpu`、`Runner::wgpu` 字段、表面创建分流、`session_ready`、双路径绘制。
- `vendor/eframe/Cargo.toml`：新增 `egui-wgpu`、`raw-window-handle`、`wgpu`（`std` + `gles` + `wgsl`）。
- `crates/apex-app/src/main.rs`：鸿蒙门控下把 `prefs.gpu_high` 传进 `NativeOptions`。
- `crates/apex-app/src/ohos.rs`：渲染器改为跟随设置（`crate::renderer(&prefs)`），不再写死 `Renderer::Glow`。

## 验证

- `./packaging/ohos/build.sh`：通过。
- 设备日志：`wgpu ready: Maleoon 916B / Other in Gl (Rgba8UnormSrgb, 3120x1880)`，表面尺寸与窗口一致。
- 界面颜色正常（用户确认），词典加载、拼写纠正可用。
- 把渲染器切回 glow：同样正常启动，两条路径互不干扰。

## 已知限制

- `desired_maximum_frame_latency = 2` 会比 glow 多一帧延迟。如果后续觉得 wgpu 下动画比 glow 更「钝」，先把它降到 1 再比较。
- 表面失效（系统回收 XComponent）后只是 `configure` 重试一次，没有重建设备。
- 每次 `[patch.crates-io]` 只能整 crate 替换，`vendor/wgpu-hal` 因此带了完整的 2.4 MB 源码（见 `2026-11-27-gles-framebuffer-srgb.md`）。
