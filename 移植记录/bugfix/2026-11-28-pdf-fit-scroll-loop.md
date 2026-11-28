# 页面尺寸不同的 PDF 滚动到第二页时反复横跳、持续闪烁

## 问题描述

打开一份相邻页面尺寸不同（例如首页 A4 竖版、次页更宽或横向）的 PDF，在「页面宽度」或「整页」适配下向下滚动，视图在第一页与第二页之间来回跳，翻不到第二页；整个过程中页面持续闪烁。

## 问题表现

- 滚轮一直往下滚，画面回到第一页，再滚又跳过去，周而复始。
- 工具栏的缩放百分比在两个数字之间来回变化。
- 页面内容每隔一帧重画一次，看起来是闪，不是黑屏也不是卡死。
- 进程没有崩溃，内存与 CPU 均正常，只在特定 PDF 上出现；同尺寸页面的 PDF 完全正常。

## 问题原因

缩放适配取的是「当前页」的尺寸，而「当前页」由滚动位置决定，两者形成闭环：

1. `crates/apex-app/src/pdf_view/pages.rs` 的 `fit_zoom` 用 `self.shown_size(self.cur)` 算缩放。
2. `cur` 由滚动时「视口顶部 30% 处那一页」得出（`pages.rs` 的 `pages_ui`）。
3. 滚动到第二页时 `cur` 变 1，缩放改按第二页尺寸计算。
4. 缩放一变，`view_top` 的「同一位置保持在顶部」逻辑（`vertical_scroll_offset`）按新缩放重设滚动偏移。
5. 重设后的偏移让视口顶部又落回第一页，`cur` 回到 0，缩放变回去，回到第 3 步。

这个循环每帧跑一次。每次循环里 `want()` 拿到的渲染宽度也在两个值之间切换，于是每帧都重新请求、替换页面纹理，画面因此闪烁。

同尺寸页面的 PDF 里换页不改变尺寸，第 3 步不会发生，闭环起不来，所以只有特定文件暴露。

## 解决方案

把适配尺寸与当前页解耦，新增 `fit_size()`：

```rust
fn fit_size(&self) -> [f32; 2] {
    let mut size = self.shown_size(self.cur);
    if self.layout == Layout::Single {
        return size;
    }
    for i in 0..self.sizes.1.len() {
        let s = self.shown_size(i);
        size = [size[0].max(s[0]), size[1].max(s[1])];
    }
    size
}
```

`fit_zoom` 改为用它：`let s = self.fit_size();`。

关键判断：

- **单页布局保留按当前页**：单页模式的翻页由按键翻页控制，内容里只有一页，滚动不会改变 `cur`，不存在闭环；而且此时用户期望的是「这一页铺满」。
- **连续与双页取全文档最大页**：整个视图只有一个缩放值（`page_boxes` 用同一个 `z` 排版所有页），所以必须以一个与滚动无关的基准计算。取最大值保证每一页都能放进可视宽度，不会把大页裁掉。
- **复用 `shown_size`**：旋转角的宽高互换只写在一处，`fit_size` 遍历时直接调它，避免把同一换算抄第二遍。

不采用「缓存缩放、只在窗口尺寸变化时重算」的写法：那需要额外记录上一次的可用尺寸，多一份状态，且和「切布局后重新适配」的既有行为容易打架；按最大页计算是无状态的。

## 修改文件

- `crates/apex-app/src/pdf_view/pages.rs`：新增 `fit_size()`，`fit_zoom()` 改用它；文件末尾新增两个单测（`fitting_ignores_the_page_at_the_top`、`a_single_page_is_fitted_to_itself`）。

## 验证

- `./packaging/ohos/build.sh`：通过，`Finished dev profile in 16.60s`，无新警告。
- `./packaging/ohos/hap.sh` + `./packaging/ohos/install.sh`：打包与覆盖安装成功，应用启动。
- 设备上（用户确认）：同一份 PDF 滚动到第二页正常翻过去，不再横跳与闪烁；缩放百分比全程固定。
- 两个单测**未运行**：`cargo check -p apex-app --target aarch64-unknown-linux-ohos --tests` 在依赖处失败（`glutin-winit` 缺 X11 的 `Glx` 变体、`alsa` 的 `libc::ioctl` 参数类型），属既有的测试环境限制，与本次改动无关。测试代码只用 `rustfmt --edition 2024` 做过语法解析检查。

## 已知限制

- 双页布局按「最大页宽 × 2」估算一行宽度。若两页宽度差异很大，缩放会比实际行宽更保守（页面比可用的略小），但不会裁掉内容；同尺寸页面无偏差。
- `fit_size()` 每次调用遍历全部页取最大值，页数极多（数千页）时每帧有 O(n) 次比较；实测开销可忽略，若将来成为热点可在 `refresh()` 时缓存。
- 改动位于共享 UI 代码，macOS / Linux / Windows 的 PDF 视图同样按最大页适配，行为一致。
- 未在其它平台实测。
