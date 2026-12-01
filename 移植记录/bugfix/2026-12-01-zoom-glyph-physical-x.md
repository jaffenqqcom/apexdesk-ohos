# 缩放优化检视：只量尺寸的段落与主排版用了不同的字形取整

## 问题描述

`4f6809d` 为缩放优化给 `LayoutJob` 加了 `glyph_bitmaps`：屏幕外的段落只量尺寸、不把字形画进图集，前提是「度量与带位图的排版完全一致」。复核时发现字形水平位置的取整两条路径不一致，破坏了这个前提。

## 问题表现

- 触发条件：非 CJK 文字（英文、数字、标点）+ `subpixel_binning` 开启（`选项 > 界面 > 更清晰的文字` 未勾选，即默认状态）。
- 带位图路径：`FontFace::allocate_glyph` 在 subpixel binning 下用 `SubpixelBin::new(h_pos)` 取整数字节位置；只量尺寸路径用 `h_pos.round()`。
- 两者在小数部分落入 `[0.125, 0.375)` 等区间时相差 1 物理像素（如 h_pos=13.3：subpixel 得 13，round 得 13；h_pos=13.6：subpixel 得 13，round 得 14）。
- 后果：同一段文字「只量尺寸」与「带位图」两次排版得到的 `Glyph.pos` 不同；屏幕外 galley 滚进屏幕重排后字形位置有 1px 跳变，`pos_from_cursor`（光标、命中测试）在边界处可能与绘制相差 1px。

## 问题原因

`vendor/epaint/src/text/text_layout.rs` 的 `layout_shaped_run` 在 `ctx.bitmaps == false` 的分支里各自实现了取整：

```rust
(Default::default(), paragraph.cursor_x_px.round() as i32)
```

而 `allocate_glyph` 内部走的是 `if self.subpixel_binning && !is_cjk { SubpixelBin::new(h_pos) } else { round }`。两条路径没有共用取整逻辑，且 `subpixel_binning` 是 `FontFace` 私有字段，text_layout 无法直接访问——当初为图省事用了 `round()`。

## 解决方案

在 `FontFace` 上新增 `pub(crate) fn physical_x(&self, h_pos: f32, is_cjk: bool) -> i32`，把 subpixel binning 与 round 的取舍集中到一处：

- `allocate_glyph` 用它计算 `physical_x`（不再用局部变量 `h_pos_round`）；
- `layout_shaped_run` 的 `bitmaps=false` 两处分支也调用它。

这样无论是否生成位图，字形位置用同一套规则，`glyph_bitmaps` 的「度量一致」前提成立。没有把 `SubpixelBin` 暴露成 pub——封装留在 `FontFace` 内，改动面最小。

## 修改文件

- `vendor/epaint/src/text/font.rs` — 抽出 `FontFace::physical_x`，`allocate_glyph` 改用它。
- `vendor/epaint/src/text/text_layout.rs` — 两个 `bitmaps=false` 分支改用 `ff.physical_x(...)`。

## 验证

- `cargo check -p apex-ohos --target aarch64-unknown-linux-ohos --offline` 通过，无新警告。
- 未验证：设备上的实际 1px 跳变（该差异极小且只在回退到屏幕内重排的瞬间出现），无针对 `glyph_bitmaps` 的自动化单测（`apex-app` 的 bin test 在本机因 `cpal → alsa` 的 E0308 编不过）。

## 检视范围说明

本次复核了 `4f6809d` 涉及的全部 diff（7 个文件），并读了 `allocate_glyph`、`SubpixelBin`、`Galley` 缓存键、图集溢出/重建路径、`DocView` 的 `bitmaps`/`visible`/`kept_bitmaps` 数据流与所有调用点。其余检查结论：字形跳过位图不影响行宽（`cursor_x_px` 用 advance width，与取整无关）；`LayoutJob` 的 `PartialEq`/`Hash` 都含 `glyph_bitmaps`，缓存不会混用；图集封顶 4096 会由 `fill_ratio()>0.8` 触发整张重建，不会无限增长；页眉页脚与脚注在段落循环外强制带位图。
