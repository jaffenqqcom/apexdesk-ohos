# 文件菜单条目 hover 底色只有文字宽，与有子菜单的条目不齐

## 问题描述

打开「文件」下拉菜单，鼠标依次移到各个条目上，hover 底色只包住文字本身，长度随文字长短变化；而「新建」「导出」「工具」这类带二级菜单的条目，底色却是整列宽。两类条目并排出现，视觉上参差不齐。

## 问题表现

- 无子菜单的条目：底色 = 图标 + 文字 + 内边距，短条目明显比长条目窄。
- 有子菜单的条目：底色横跨整个菜单列，左边缘与无子菜单条目对齐、右边缘多出一截。
- 鼠标在同一列上下移动时，底色右边缘来回跳。
- 只在「文件」下拉菜单里出现；工具条本体的按钮正常。

## 问题原因

菜单条目有两条绘制路径，宽度算法不同：

**无子菜单条目**走 `toolstrip.rs::small()` 的 `Style::Toolstrip` 分支：`small_rect()` 按「图标 + 文字 + 内边距」算出矩形，`hover_fill(ui, rect, ...)` 用的就是这个矩形。

**有子菜单条目**走 `small_sub_menu_dyn()` 的同一分支，但它在 `small_rect()` 之后多做了一步：

```rust
let rect = Rect::from_min_size(rect.min, vec2(rect.width().max(ui.available_width()), rect.height()));
```

即把矩形右侧拉到整列宽，底色自然铺满。

文件下拉菜单由 `toolstrip_bar.rs:97` / `:135` 的 popup 直接调用 `self.file_menu(ui)`，没有经过 `with_style(Style::Menu)`，所以只走 `Style::Toolstrip` 自绘分支，`Style::Menu` 下的 `menu_row`（egui `Button`）与本次无关。

## 解决方案

让无子菜单条目照抄有子菜单条目那一步，不多写新逻辑：

```rust
pub fn small(...) -> Response {
    small_dyn(ui, icon, label, hover, accent, selected, false)
}

/// A small button whose fill spans the whole column, the way the entries
/// that open a submenu already draw theirs.
pub fn small_row(...) -> Response {
    small_dyn(ui, icon, label, hover, accent, selected, true)
}

fn small_dyn(..., full_row: bool) -> Response {
    ...
    let (rect, g) = small_rect(ui, icon, label, false);
    // As wide as the column, like the entries that open a submenu.
    let rect = if full_row {
        Rect::from_min_size(rect.min, vec2(rect.width().max(ui.available_width()), rect.height()))
    } else {
        rect
    };
    ...
}
```

`file_menu.rs` 里 4 处条目绘制（`item`、`tip_item`、签名条目、嵌入字体条目）改调 `small_row`。

关键判断：

- **不给 `small()` 本身加扩宽**：它同时用于工具条的横向按钮，无条件扩宽会让第一个按钮吃掉整行。
- **不改 `menu_row` / `sub_menu_dyn`**：它们只在 `Style::Menu`（经典菜单栏的标签页）下生效，文件下拉菜单走不到；改了既不生效又扩大影响面。
- **`small()` 的签名与所有既有调用点不变**，只有新增的 `small_row` 使用 `full_row = true`。

## 修改文件

- `crates/apex-app/src/toolstrip.rs`：`small()` 拆成 `small_dyn(..., full_row)`，新增 `small_row()`，`Toolstrip` 分支按 `full_row` 决定是否把矩形拉到列宽。
- `crates/apex-app/src/app/file_menu.rs`：4 处 `toolstrip::small(` 改为 `toolstrip::small_row(`。

## 验证

- `./packaging/ohos/build.sh`：通过，`Finished dev profile`。
- `./packaging/ohos/hap.sh` + `./packaging/ohos/install.sh`：打包与覆盖安装成功。
- 设备上打开「文件」菜单：无子菜单条目与有子菜单条目底色等宽，右边缘对齐（人工确认）。
- 工具条上的同类按钮不受影响：`small()` 仍走 `full_row = false`。
