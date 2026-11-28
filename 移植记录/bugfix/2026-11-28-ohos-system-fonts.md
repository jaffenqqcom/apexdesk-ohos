# 鸿蒙上界面与文档用的是 egui 自带字体

## 问题描述

鸿蒙版启动后，界面的拉丁字母、文档正文、等宽代码用的是 egui 打包的 Ubuntu-Light 与 Hack，而不是系统字体。系统的 HarmonyOS Sans、Noto Serif、Noto Sans Mono 一个都没被用上，阿拉伯文、希伯来文、泰文甚至显示为方框。

## 问题表现

- 界面里的英文与系统其它应用字形不一致（无衬线但不是 HarmonyOS Sans）。
- 文档默认字体（`Face::Serif`）显示为无衬线：serif 桶里没有任何字体，落到 egui 的兜底链。
- 代码块（`Face::Mono`）用 Hack，而不是系统的 Noto Sans Mono。
- 含阿拉伯、希伯来、泰文的文档出现方框。
- 彩色 emoji 显示为单色（未处理，见「已知限制」）。

## 问题原因

`crates/apex-app/src/fonts.rs` 的 `FACES` 与 `crates/apex-app/src/fonts/cjk.rs` 的 `script_files` 都是**按文件名**找字体，候选名来自 Windows/macOS/Linux（`notosans-regular.ttf`、`segoeui.ttf`、`arial.ttf`、`notonaskharabic-regular.ttf`…）。鸿蒙的命名完全不同：

| 需要 | 候选名示例 | 鸿蒙实际文件 |
| --- | --- | --- |
| sans | notosans-regular.ttf | HarmonyOS_Sans.ttf |
| serif | times.ttf / notoserif-regular.ttf | NotoSerif[wdth,wght].ttf |
| mono | dejavusansmono.ttf | NotoSansMono[wdth,wght].ttf |
| 阿拉伯 | notonaskharabic-regular.ttf | HarmonyOS_Sans_Naskh_Arabic_UI.ttf |

设备 `/system/fonts` 有 263 个文件，候选名逐个比对**零命中**，于是 `names` 全空，三个桶都退到 egui 自带链。

鸿蒙本身有权威配置 `/system/etc/fontconfig.json`（32 KB）：`fontdir` 给出目录、`generic` 给出通用族（HarmonyOS Sans / Noto Serif / Noto Sans Mono）、`fallback` 按脚本给出回退族名。项目的 Android 分支读过 `font_fallback.xml`，鸿蒙分支没读。

## 解决方案

新增 `crates/apex-app/src/fonts/ohos.rs`（仅 OHOS 编译）：

- 解析 `fontconfig.json`，取 `fontdir` / `generic` / `fallback`。
- 扫描配置里的目录，复用现有的 `build_db`（`read_faces` 读 `name` 表得到族名）建「族名 → 各字重面」索引，不另写一份解析。
- `is_kind()` 把 `generic` 的族名分成 sans / serif / mono：serif 含 `serif`，mono 含 `mono`，其余且不含 `digit` / `condensed` 的算 sans。族名先精确匹配，再允许前缀匹配（ttc 里的 `Noto Serif CJK JP` 对应配置里的 `Noto Serif`）。
- `load_faces()` 把三个族的常规面注册进 `defs`，键沿用 `FACES` 的名字（`sans` / `sans-b` …），安装时的建链代码不需要改。
- `script_faces(tag)` 按 `und-Arab` / `und-Hebr` / `und-Thai` / `und-Deva` 取回退族的面，`cjk::update` 在鸿蒙下改用它，`script_files` 在鸿蒙下不再编译。

为什么按族名而不是继续猜文件名：

- 族名是字体自己 `name` 表里的内容，与配置里的 `generic`/`fallback` 同源，系统改名或换字体不会失配。
- 文件名是厂商随意的（`[wdth,wght]` 这种变量字体标记会进文件名），猜不完。
- 扫描只需要一次：`build_db` 本来就在启动时跑，56 个文件 → 237 个族，实测约 16–52 ms。

另外两处配套：

- `fonts::font_dirs()` 的鸿蒙分支优先用配置里的 `fontdir`（只有 `/system/fonts`），读不到再退回能力层的四个目录。此前那四个目录里有三个是空的。
- `fonts::read_face()` 修正 name 表解码：Windows 平台 encoding 10 是 Unicode 全平面（UTF-32BE），此前按 UTF-16 解，这类字体的名字整段变乱码。

## 修改文件

- `crates/apex-app/src/fonts/ohos.rs`（新增）：读 `fontconfig.json`、建族名索引、注册 sans/serif/mono、按脚本取回退族。
- `crates/apex-app/src/fonts.rs`：`font_dirs()` 鸿蒙分支改用配置目录；`install()` 的扫描与字体选择在鸿蒙下走 `ohos`；`read_face()` 修正 UTF-32 名称解码。
- `crates/apex-app/src/fonts/cjk.rs`：非 CJK 脚本改按配置的族名取字体；`script_files()` 在鸿蒙下不再编译。

## 验证

- `./packaging/ohos/build.sh`：通过。
- 设备日志（debug 包）：
  `system fonts: 237 families from 260 file(s) in 1 directory(ies) in 16 ms, generic ["HarmonyOS Sans", "HarmonyOS Sans Condensed", "HarmonyOS Sans Digit", "Noto Serif", "Noto Sans Mono"]`，随后 `Sans text uses HarmonyOS Sans`、`Serif text uses Noto Serif`、`Mono text uses Noto Sans Mono`。
- 设备上人工确认：界面拉丁字符与系统一致，文档正文为衬线，代码块为等宽。
- 阿拉伯/希伯来/泰文：族名解析已按配置接通，**未实测**（没有可用的测试文档）。

## 已知限制

- 彩色 emoji 未处理：系统的 `HMOSColorEmojiCompat.ttf` 是彩色位图字库，epaint 只渲染单色轮廓，塞进去会出黑块，仍用 egui 自带的单色 NotoEmoji。
- 界面语言是日文/韩文/繁体时，中文字面仍按原逻辑加载对应区域的 CJK 字体，不走 `preload` 的简体面。
- `fontconfig.json` 的字段名（`fontdir`/`generic`/`fallback`）是鸿蒙当前版本的定义；若系统改结构，`load()` 会记 warn 并退回能力层的目录列表。
