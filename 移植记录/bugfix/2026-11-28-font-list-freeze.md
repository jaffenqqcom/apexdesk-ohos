# 滚动字体下拉列表后窗口无响应，列表里还有乱码

## 问题描述

文档「字体」对话框里滑动字体列表，滑几下之后窗口就不再响应输入（系统判为无响应）；列表里少数条目显示成图形或乱码，而不是字体名。

## 问题表现

- 列表内容越多、滑得越快，越容易卡死；卡住时窗口不重绘、不响应点击。
- 进程并没有崩溃，RSS 约 200–230 MB，CPU 不高，属于「主线程在做很长的活」而不是死循环。
- 列表里的 `FTSymbol`、`FTToken` 等符号字体，名字显示成一串图形符号。

## 问题原因

**卡死：预览触发了字体加载与图集重建**

`crates/apex-app/src/common.rs` 的字体下拉每一行都调用 `fonts::preview_font(name, 15.0)`，用它自己的字形画出名字。原来的 `preview_font` 只要字体文件小于 3 MB 就调 `font_for()`，而 `font_for()` 会把该族加入 `requested`：下一帧 `apply()` 读整个字体文件、把它注册进 `defs`，并 `ctx.set_fonts()` —— 这会**重建整张字形图集**。

一屏十几行、整列表 237 个族，一次滑动就触发上百次「读文件 + 重建图集」，主线程被占满，输入排不上队，系统报无响应。

**乱码：符号字体用自身字形渲染名字**

`FTToken`、`FTSymbol` 这类 fonts 把 ASCII 字母映射成图形符号（它们的用途就是画符号）。用它们自己的字形去画「FTToken」这个名字，得到的就是一串图形 —— 看起来像乱码，实际上是字体本身的设计。

（字体名 decode 的另一处问题 —— Windows encoding 10 被当成 UTF-16 —— 见 `2026-11-28-ohos-system-fonts.md`，一并修掉了。）

## 解决方案

`preview_font()` 改为**只用已经注册进 egui 的族**：

```rust
let Some(key) = resolve(&d, name) else { return FontId::proportional(size) };
let family = FontFamily::Name(egui_name(&key, 0).into());
if defs.families.contains_key(&family) { FontId::new(size, family) } else { FontId::proportional(size) }
```

只查表，不读文件、不注册字体，因此滚动列表不再改变字体集，也不会触发图集重建。

代价与取舍：

- 没用过的字体在列表里先按界面字体显示，用户选用后才会以自身字形预览。
- 换来的是滚动恒定开销（每行一次查表），以及符号字体的名字不再显示成图形。
- 另一条路是保留预览但把它挪到后台线程加载，可图集重建必须在 UI 线程，治不了根，且引入跨线程字体注册的复杂度。

## 修改文件

- `crates/apex-app/src/fonts.rs`：`preview_font()` 改为只接受已注册的族，删除原来的「文件小于 3 MB 就加载」判断。

## 验证

- `./packaging/ohos/build.sh`：通过；`hap.sh` 打包、`install.sh` 覆盖安装成功。
- 设备上人工确认（用户）：字体列表来回快速滑动不再卡，列表显示正常。

## 已知限制

- 列表预览从「全部字体」缩小到「已用过的字体」。要在全部字体上保留预览，需要把字形图集的重建改成增量，属于 epaint 的改动。
- 改动位于共享 UI 代码，macOS/Linux/Windows 的字体列表同样变成「已用过的字体才预览」，行为一致。
