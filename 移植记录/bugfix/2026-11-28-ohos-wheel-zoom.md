# Ctrl+滚轮缩放：文档、PDF、幻灯片没有接，表格一格跳太多

## 问题描述

按住 Ctrl 滚动鼠标滚轮，对文档（Word）、PDF、幻灯片都不起作用，什么都不发生；对表格虽然能用，但滚一格放大的幅度远超「点一下右下角放大按钮」；甘特图的时间单位会连着跳好几档。接通之后又暴露出两个后续问题：Word 和 Excel 缩放卡顿，长文档出现 ANR。

## 问题表现

- 文档 / PDF / 幻灯片：Ctrl+滚轮完全没有反应，页面既不滚也不缩。
- 表格：滚一格约放大 65%，点一次按钮只放大 10%。
- 甘特图：滚一格时间单位连跳多档。
- 接通后：Word 长文档缩放明显卡顿，继续操作出现 ANR；Excel 有明显顿挫。
- 同一时刻 PDF 与幻灯片是顺的。

## 问题原因

**一、没有视图读缩放量**

egui 把「带 Ctrl 的滚轮」转成 `zoom_delta`，同时把滚动量清零（`input_state/mod.rs` 的 `is_zoom` 分支）。也就是说按住 Ctrl 时滚动量是 0、缩放量非 0。文档、PDF、幻灯片三处只把滚轮交给 `ScrollArea`，没有读缩放量——于是既不滚也不缩。

当时只有 `crates/apex-app/src/sheet_view.rs` 读了 `i.zoom_delta()`，所以表格是唯一「能用」的视图。

**二、`zoom_delta` 的步进由平滑量决定**

`zoom_delta` = `exp(scroll_zoom_speed × smooth_wheel_delta)`，`scroll_zoom_speed` 默认 0.01。OHOS 的滚轮事件是 `MouseWheelUnit::Point`，一格位移对应的值较大，一格累积下来约 65%——这就是表格「太灵敏」。

**三、`zoom_delta` 是跨帧平滑的**

它不是「一格一个值」，而是把一格摊到很多帧里，每帧给一小段。接上之后：

- 文档每改变一次 zoom 就要重排全文（`doc_view::build_pass` 里 zoom 变就会丢弃所有段落布局缓存），一帧重排一次 → 卡顿；一秒钟六十次 → ANR。
- Excel 每改变一次 zoom 就要重算网格几何并重绘，同样按帧叠加。
- 甘特图把「`zoom_delta` 不等于 1」当作「要切一档时间单位」，而它在很多帧里都不等于 1，于是每帧切一档。

PDF 与幻灯片之所以顺：前者只重新请求纹理（异步），后者只是重画矢量，都不需要重排。

## 解决方案

四条一起：

1. **读原始滚轮事件，一格算一步**。不再用 `zoom_delta`，改为扫描 `i.events` 里的 `Event::MouseWheel`（只取带 Ctrl 的），按 `delta.y` 的符号累加，一帧内最多三步。
2. **步进与工具栏按钮共用同一个函数**。抽出 `zoom_in(zoom)` / `zoom_out(zoom)`：把当前 zoom 取整到 0.1 档，再 ±0.1，范围由常量 `ZOOM_MIN`（0.25）与 `ZOOM_MAX`（4.0）给出。工具栏的大按钮、状态栏的小加减、四个视图的滚轮全部落到这两个函数上，滚一格和点一次落在同一个值。
3. **越界不平移**。`zoom_in` 在已经超过上限时返回原值而不是把它拉回 4.0——「适配页面」可能给出 5.0，拉回会让放大变成缩小。
4. **节流**。连续滚动时每帧都有一个滚轮事件，把步数攒在 `ctx.data` 里，最多每 60 毫秒放行一次（约十六次每秒），第一格仍然当帧生效，并用 `request_repaint_after` 保证攒下的步数一定会被应用。

关键判断：

- **不用 `zoom_delta` 是把「手感」交给视图**：平滑适合滚动，不适合需要重排的缩放。
- **步进交给按钮的函数，而不是复制一份公式**：复制出来的公式一旦和按钮改得不一致，就会出现「滚一格和点一下差一点」的问题，而这种偏差很难被注意到。
- **节流而不是延迟到停止后**：延迟到停止会有明显的「滚了没反应」，节流仍然实时，只是合并了中间帧。
- **上限取 3 步**：一次滚太快时限制单次跳幅，避免一瞬间从 100% 跳到 400%。

## 修改文件

- `crates/apex-app/src/common.rs`：新增 `ZOOM_MIN` / `ZOOM_MAX` / `zoom_in` / `zoom_out` / `zoom_stepped` / `wheel_zoom_steps`；`zoom_group_with` 与 `zoom_control` 的四个加减压按钮改为调用 `zoom_in` / `zoom_out`。
- `crates/apex-app/src/doc_view.rs`：`canvas()` 里接管 Ctrl+滚轮，走 `zoom_stepped`。
- `crates/apex-app/src/pdf_view/pages.rs`：`pages_ui()` 里接管，先放弃「适配」再缩放。
- `crates/apex-app/src/slides_view.rs`：`canvas()` 里接管，同样先放弃「适配」。
- `crates/apex-app/src/sheet_view.rs`：原来的 `zoom_delta` 换成 `wheel_zoom_steps` + `zoom_stepped`。
- `crates/apex-app/src/sheet_view/gantt.rs`：时间单位改为每格一档，不再每帧一档。

## 验证

- `crates/apex-app/src/common.rs` 新增 3 个单测：一格等于一次按钮、上下限处不动、非整十的 zoom 会先归到整档。原 crate 在本目标上跑不了 `cargo test`，所以把同三个断言放进独立 harness 用 `rustc --test` 跑过：**3 passed; 0 failed**。
- `./packaging/ohos/build.sh`：通过，仅 2 个既有 warning。
- 设备实测：表格滚一格等于点一次放大；文档、PDF、幻灯片都能用 Ctrl+滚轮缩放；甘特图一格一档。
- 设备实测手感：Word 与 Excel 经节流后不再卡顿，ANR 未再出现（用户确认「现在这样可以」）。
- **未验证**：在分屏且两个窗格各开一个文档时轮流缩放，节流状态按视图 id 分开存放，没有专门测过。
