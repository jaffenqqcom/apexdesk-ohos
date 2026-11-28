# PDF 字体发虚：OHOS 后端没有上报纹理尺寸上限

## 问题描述

在 HarmonyOS 上打开 PDF，正文的文字边缘发虚，笔画细节糊成一片。放大后不改善，反而更糊。其它格式（Word、Excel、幻灯片、笔记本、数据库）的正文没有这个问题，因为它们用 egui 的字体直接绘制，不经过纹理。

## 问题表现

- 一打开 PDF（默认适配页面宽度）文字就是糊的，不需要任何操作。
- 用缩放放大，字更大但更糊。
- 同一个文件在桌面上清楚，在设备上糊。
- 换哪份 PDF 都一样，与文件本身的分辨率无关。

## 问题原因

三层叠加，根子在平台后端少报了一个能力值。

1. PDF 页按「页面宽度 × 缩放 × 屏幕密度」请求纹理像素（`crates/apex-app/src/pdf_view/pages.rs:203`）：

   ```
   612pt × 2.24 × 2.21 ≈ 3025 物理像素 → 量化后请求 3072
   ```

2. 加载纹理前会按 egui 的纹理上限缩小（`crates/apex-app/src/pdf_view.rs:480`）：

   ```rust
   let side = ctx.input(|i| i.max_texture_side).max(64);
   let (size, rgba) = fit_side(d.size, d.rgba, side);
   ```

   `max_texture_side` 在 egui 里的初始值是 **2048**（`epaint/src/text/mod.rs:61`，注释写着 "Small but portable"），只有渲染后端主动上报真实上限才会变大。

3. 桌面后端会上报：`vendor/egui-winit/src/lib.rs:190` 收下 `painter.max_texture_side()` 并写入 `RawInput.max_texture_side`。**OHOS 后端构造 `RawInput` 时没有这一项**，于是 egui 一直按 2048 处理。

结果是：3072 的请求被 `fit_side` 砍到 2048，再放大铺满 3025 物理像素的页面，放大 1.48 倍，文字自然发虚。

加重因素有两个：

- `fit_side` 缩小用的是最近邻取样（`crates/apex-app/src/pdf_view.rs:229`，`x * w / nw`），没有区域平均，笔画细节进一步丢失。
- 纹理结构体记录的是**请求值** 3072（`pdf_view.rs:483` 的 `Tex { width: d.width, .. }`），`want` 据此判断「尺寸已满足」（`pdf_view.rs:494`），不会重新请求，所以缩放也救不回来。

## 解决方案

在 OHOS 后端把真实上限告诉 egui，与桌面后端走同一条通道：

- `vendor/eframe/src/ohos/mod.rs`：新增 `Runner::max_texture_side()`，wgpu 后端存在时取它的上限，否则取 glow 的 `egui_glow::Painter::max_texture_side()`；`run_frame` 构造 `RawInput` 时填 `max_texture_side`。
- `vendor/eframe/src/ohos/wgpu_backend.rs`：新增 `max_texture_side()`，返回 `device.limits().max_texture_dimension_2d`。

关键判断：

- **补上报，而不是在 PDF 视图里绕过**：上限是后端能力，只有后端知道；在 `pdf_view` 里写死一个大数字会在真正只有 2048 的设备上分配失败。
- **与上游一致**：桌面路径就是 `RawInput.max_texture_side`，这里只是把 OHOS 漏掉的那一步补上，不改 egui 的任何行为。
- **两个后端都补**：项目有 glow 与 wgpu 两条渲染路径，只补一条会让另一个仍然模糊。
- **不动 `fit_side` 的取样方式**：补上报之后，PDF 的请求（3072）低于真实上限，`fit_side` 不再被触发，最近邻取样的问题不会出现；改动取样反而是为不发生的事情付代价。

## 修改文件

- `vendor/eframe/src/ohos/mod.rs`：新增 `Runner::max_texture_side()`（wgpu 优先、否则 glow），并在 `run_frame` 的 `RawInput` 里填上。OHOS 专属文件，不影响其它平台。
- `vendor/eframe/src/ohos/wgpu_backend.rs`：新增 `WgpuBackend::max_texture_side()`，构造时从设备 limits 取一次并存入字段，不再每帧向设备要一整个 `Limits` 结构。
- `crates/apex-app/src/pdf_view/pages.rs`：页纹理宽度的上限由写死的 6000 改为设备上限（用新常量 `MAX_PAGE_PX` 封顶在 8192，避免一页占掉几百 MB）。
- `crates/apex-app/src/images.rs`：图片纹理上限由 4096 降到 3072，屏幕 3120 像素宽已经用不上更多，而 4096² 单张就是 64 MiB。

## 验证

- `./packaging/ohos/build.sh`：`Finished dev profile in 15m 54s`，EXIT=0（改 eframe 会重编它上游的整条依赖链，所以耗时远长于平时）。
- `./packaging/ohos/hap.sh --debug` + `./packaging/ohos/install.sh`：`BUILD SUCCESSFUL in 24s 459ms`，覆盖安装并启动成功。
- 设备侧：打开之前发虚的那份 PDF，**正文变清晰**（用户确认「现在好了」）。

## 同一处修复带来的其它变化

`max_texture_side` 变大后被三处代码读到，行为都朝清晰方向变化：

- **插入的图片**（Word、Excel、幻灯片、笔记本、数据库里的图）：`crates/apex-app/src/images.rs:545` 的 `clamp(64, MAX_TEXTURE_SIDE)` 从取到 2048 变成取到项目自设的 4096，大图不再被压到一半再放大。
- **幻灯片的字号上限**：`crates/apex-app/src/slides_view/text.rs:115` 用「纹理上限 / (4 × 屏幕密度)」反推一个字形能有多大，从约 232 像素升到约 927 像素（clamp 保护仍是 1024）。之前被强行缩到 232 的大标题，现在按真实尺寸绘制。
- **字体图集宽度**：`vendor/epaint/src/text/fonts.rs:980` 用 `max_texture_side.at_most(16384)`，从 2048 变成 8192。这是 egui 在桌面上的既定行为，修好后 OHOS 与桌面一致。

## 未验证与遗留

- **未验证**：幻灯片的大字号版式本轮没有实测，只做了代码推演。打开一个标题字号很大的 PPT 才能确认字变清楚且版式没跑位。
- **未验证**：带多张大图的 Word 文档显存占用没有实测。
- **已处理**：图片纹理上限从 4096 降到 3072。上报真实上限后，一张 4000×3000 的照片会按原尺寸上传（约 48 MiB），同一文档显示十张就是 480 MiB；3072 覆盖 3120 像素宽的屏幕，峰值回到约 36 MiB 一张。
- **已处理**：页纹理写死的 6000 上限改为设备上限。适配视图下再放大两倍以上本来会顶在 6000、越放越糊，现在跟随设备上限，8192 封顶。
- **已知风险**：8192 封顶意味着极端放大时单页纹理可达 256 MiB。正常阅读不会触到这个量级（适配视图约 3072），但如果把页面放大到适配的十余倍，内存占用会明显上升。
