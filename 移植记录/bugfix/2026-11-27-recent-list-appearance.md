# 最近文件列表：标题偏白、hover 无底色、开始页不对齐

## 问题描述

最近文件列表有三处外观问题，两个位置共用同一段绘制逻辑：

1. 文件菜单右侧「最近的文件」标题比左边菜单文字白一档。
2. 同一个菜单里的最近文件条目、以及开始页的最近文件条目，鼠标移上去没有底色变化。
3. 开始页的最近文件列表每一行左右边缘都不齐，文件名、目录名的终点参差。

## 问题表现

- 标题：深色主题下接近纯白，与同屏菜单项文字的灰色对比明显。
- 条目：鼠标经过时毫无反馈，只有点击才有反应；条目看起来不像可点的行。
- 开始页：短文件名的行窄、长文件名的行宽，且每行各自居中，左边缘和右边缘都随内容浮动；目录名在各自行内右对齐，于是目录列的起点也参差。

## 问题原因

**标题偏白**：三处标题都用 `RichText::new(tr("start.recent")).strong()`。egui 的 `strong_text_color()` 取 `visuals.widgets.active.text_color()`，深色主题下接近纯白；而菜单条目文字走 `visuals.text_color()`（偏灰）。

**hover 无底色**：两处列表项都是 `egui::Button::...frame(false)`。egui 在无 frame 时只保留 `inner_margin`，不画背景，hover 状态也就没有底色可言。

**开始页不对齐**：列表在 `ui.vertical_centered` 内，每行是

```rust
egui::Button::new(...).min_size(egui::vec2(420.0, 0.0))
```

`min_size` 只是下限，实际宽度 = max(内容宽, 420)，随文件名与目录名长短变化；又因为父布局居中，每行都按自己的宽度居中，左右边缘一起浮动。`right_text` 内部的 `Atom::grow()` 只把目录推到「本行按钮」的右边缘，改变不了行宽本身。

**另一处不易察觉的分配问题**：`Button::truncate()` 在没有显式可收缩项时，会把**第一个 Text atom（即文件名）**标成 shrink。于是空间不足时先压的是文件名，目录反倒按自身宽度优先占位。这与「文件名是主要信息」的直觉相反。

## 解决方案

**标题**：三处去掉 `.strong()`，用默认 `text_color()`，与同屏文字同色同字重。

**hover 底色**：`.frame(true).frame_when_inactive(false)`。egui 对这两个开关的组合语义正是「静止不画框、交互时画框」，所以没有背景时是一行纯文字，hover 时整行出底色。

**行宽**：开始页取 `ui.available_width().min(START_RECENT_WIDTH)`（560），菜单里取列宽。整个列表只算一次，所有行共用，`min_size` 用这个宽度配 `toolstrip::ROW_H`，行高与菜单条目一致。

**列分配改为「文件名优先、目录弹性、裁头留尾」**：新增 `recent_dir()`：

```rust
let room = (row_w - padding - text_width(name) - text_width("   ") - text_width(" ")).max(0.0);
if text_width(dir) <= room { return dir.to_owned(); }
let head = tail_len(&chars, room, |candidate| text_width(candidate));
format!("…{}", chars[chars.len() - head..].iter().collect::<String>())
```

要点：

- **文件名不参与收缩**：目录先被裁到剩余宽度，布局不会再去压文件名。
- **三个字符的间隔**：`text_width("   ")` 从可用宽度里扣掉，保证两者至少隔着三个字符。
- **裁头留尾**：目录的身份在尾部（`…/项目/报告.pdf`），所以二分出「能放下的最长尾部」，前面用一个 `…` 代替。
- **余量取一个空格宽**：按钮的内边距实际是 `button_padding` 减去描边宽，与 `button_padding` 有出入。估算偏小只会让目录离右边缘远一点（`Atom::grow()` 会补上），偏大才会挤压文件名，所以按「宁小勿大」留一个空格。
- **保留 `.truncate()` 作兜底**：正常情况不触发；万一测量偏差导致超宽，宁可省略也不换行。

为什么不采用其它做法：

- `Button::truncate()` 的自动省略只会在**尾部**加省略号，方向与「保留目录尾部」相反，且它优先压文件名。
- 手动给目录 atom 设 `shrink = true` 同样走 Truncate，还是裁尾；而且要绕过 `right_text` 手工拼 `Atoms`，代码更长。
- 固定按字符数截断（旧的 `short_dir`，34 字符）与实际像素宽度无关，字号或语言一换就失准。

## 修改文件

- `crates/apex-app/src/app/file_menu.rs`：标题去掉 `strong()`；最近列表行宽改列宽、加 `frame_when_inactive(false)`、目录改用 `recent_dir()`；删除旧的 `short_dir`；新增 `text_width`、`recent_dir`、`tail_len` 与 `tail_len` 的单测。
- `crates/apex-app/src/app.rs`：新增 `START_RECENT_WIDTH`；开始页标题去掉 `strong()`；行宽固定为 `min(可用宽, START_RECENT_WIDTH)`；列表项加 `frame_when_inactive(false)`；目录改用 `file_menu::recent_dir()`。
- `crates/apex-app/src/app/phone.rs`：手机开始页的同一标题去掉 `strong()`，避免桌面与手机两套布局颜色不一致。

## 验证

- `./packaging/ohos/build.sh`：通过，`Finished dev profile in 26.67s`，无新增警告。
- `./packaging/ohos/hap.sh`：`BUILD SUCCESSFUL`；`./packaging/ohos/install.sh`：覆盖安装成功并启动。
- `cargo test -p apex-app --target aarch64-unknown-linux-ohos tail_len`：**未能运行**。编译在依赖 `alsa` 处失败（`libc::ioctl` 的 `request` 参数在 ohos target 上是 `u64`，`libc` 声明为 `i32`），属既有的测试环境限制，与本次改动无关。`tail_len` 的两个单测（边界、空路径）保留在 `file_menu.rs` 末尾，供具备宿主 target 的环境运行。
- 设备观察（人工确认）：标题与菜单文字同色；两条列表 hover 都有整行底色；开始页各行左右边缘对齐；长目录显示为 `…/尾部`。

## 已知限制

- 行宽上限 560 是设计取值，窗口更宽时列表不跟着拉伸；需要改宽度只需动 `START_RECENT_WIDTH`。
- 目录宽度按 `TextStyle::Button` 的字体现测；若某个主题把按钮字体换成等宽体，测量仍准确，只是可容纳的字符数会变。
- 未在 macOS / Linux / Windows 上实测。这些改动位于共享 UI 代码，所有平台同时生效，逻辑与平台无关。
