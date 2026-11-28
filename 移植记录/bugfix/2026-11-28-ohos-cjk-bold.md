# 中文加粗没有效果（英文正常）

## 问题描述

文档里的中文选中加粗后笔画不变，英文加粗正常；切换加粗时光标长度还会变。

## 问题表现

- 中文加粗前后字形完全一致，只感觉行宽略有变化。
- 同一段落里的英文加粗有明显效果。
- 在空行上切换加粗，光标长度变短/变长。

## 问题原因

三处叠加，只有全部修掉才看得到粗体。

**一、启动时加载的中文面被换掉**

`fonts::install()` 先调 `cjk::preload()` 加载系统的 `HarmonyOS_Sans_SC.ttf`，随后调 `cjk::update()`。`update()` 的第一段是：

```rust
if let Some(r) = ui && st.region != Some(r) {
    // 把所有 st.names 里的字体从每条链上摘掉
    *st = State { region: Some(r), ..Default::default() };
}
```

`preload()` 只填了 `covered |= HAN`，没有设置 `st.region`，于是 `update()` 认为「区域变了」，把刚加载的 SC 面**从所有链上摘除**，改加载 `NotoSansCJK-Regular.ttc`。诊断日志里的粗体链正是：

```
sans-b: [HarmonyOS_Sans#bold, HarmonyOS_Sans, Ubuntu-Light, NotoEmoji, emoji-icon-font, NotoSansCJK-Regular.ttc#2]
```

SC 完全不在链上，而 `NotoSansCJK-Regular.ttc` 是静态合集：没有粗体文件，也没有 `wght` 轴 —— 中文只有常规一档。

**二、按名加载的族查不到中文粗体**

`apply()` 给文档自己的字体（`f:{name}:{slot}`）建链时，靠 `cjk::bold_of()` 把中文面换成它的粗体面。`preload()` 造出了 SC 的粗体实例，却只推进了链，**没有登记 `st.bold`**，所以 `bold_of()` 一律返回 `None`。

**三、静态 CJK 字体无法用轴加粗**

文档的中文字体名（宋体等）经 `cjk_fonts::stand_in()` 解析到 `Noto Serif CJK SC` 这类**静态**合集，既没有粗体面，也没有 `wght` 轴。即使链修好，它自己的常规面仍排在前面，Han 字形由它提供，粗体无从谈起。设备上也没有第二款可用的中文粗体（只有 FZ 系列的 `*-Bold`，字族不同）。

**光标长度变化**的原因：加粗时链首换成了行高不同的字体，而中文字形仍取自常规面 —— 于是「光标按新字体画、字没变粗」。

## 解决方案

1. `cjk::preload()` 加载系统中文面后**认领区域**：界面语言是简体中文（或非 CJK）时置 `st.region = Some(Region::Sc)`，`update()` 不再替换它；日文/韩文/繁体仍按各自的区域走原逻辑。认领放在是否可变量之外，静态面同样生效。
2. `preload()` 同时把 `(常规名, 粗体名)` 登记进 `st.bold`，`bold_of()` 才能按名字找到粗体面。
3. `apply()` 给「没有粗体面的族」补一档粗体：
   - 文件带 `wght` 轴 → 用同一份字节造 `wght=700` 的实例（真粗体）；
   - 没有轴 → **合成加粗**：复制该面，标上坐标 `sbld`，栅格化时在填充之外再沿轮廓描一圈。

合成加粗放在 `vendor/epaint`：

```rust
// font.rs
const SYNTHETIC_BOLD: skrifa::Tag = skrifa::Tag::new(b"sbld");
let stroke_width = if synthetic_bold { (scale * 0.035).max(0.7) } else { 0.0 };
ctx.fill_path(&path);
if stroke_width > 0.0 { ctx.set_stroke(kurbo::Stroke::new(stroke_width)); ctx.stroke_path(&path); }
```

为什么用坐标标记而不是给 `FontTweak` 加字段：`egui` 在 `style.rs` 里对 `FontTweak` 做了**穷尽解构**，加字段会让上游 crate 编译失败；而 `sbld` 不是任何字体拥有的轴，`AxisCollection::location()` 对未知轴是忽略的（skrifa 文档写明），所以字形、字宽、行高都不受影响 —— 光标长度因此与常规一致。

为什么不把中文字体统一换成 `HarmonyOS_Sans_SC`：文档指定了宋体等衬线字体时，换面会让字形走样；合成加粗保留原字形，只加笔画的粗细。

## 修改文件

- `crates/apex-app/src/fonts/cjk.rs`：`preload()` 认领区域、登记 `st.bold`、为系统中文面造 `wght=700` 实例。
- `crates/apex-app/src/fonts/ohos.rs`：`bold_weight()` 读 `wght` 轴范围；`bold_instance()` 造真粗体实例；`synthetic_bold()` 复制面并标 `sbld`。
- `crates/apex-app/src/fonts.rs`：`apply()` 给无粗体面的族插入真粗体或合成粗体。
- `vendor/epaint/src/text/font.rs`：识别 `sbld` 坐标，栅格化时描边；包围盒按描边宽度放大。

## 验证

- `./packaging/ohos/build.sh`：通过。
- 设备日志：`CJK bold instance loaded: /system/fonts/HarmonyOS_Sans_SC.ttf face 0`，粗体链里 `HarmonyOS_Sans_SC.ttf#0#bold` 排在 `HarmonyOS_Sans_SC.ttf#0` 之前。
- 设备上人工确认（用户）：中文加粗有明显笔画加粗，光标长度与常规一致，英文加粗不受影响。

## 已知限制

- 合成加粗的描边宽度是字号的 3.5%（下限 0.7 px），在超大字号下笔画偏粗；需要时可调 `SYNTHETIC_BOLD_STROKE_RATIO`。
- 合成加粗会复制一份字形数据：文档用了 10 MB 级的中文字体时，首次加粗多占同等内存。
- 加粗与粗斜体同时缺面时，合成加粗作用于常规面，斜体仍靠合成倾斜（与修复前一致）。
