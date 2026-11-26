# ApexDesk 的 HarmonyOS 移植

这里的「移植」指同一份 Rust 程序在 HarmonyOS 上运行：图形界面仍由 egui 绘制，
但窗口、表面、输入和系统能力改由鸿蒙的原生层提供。桌面构建不带任何鸿蒙代码。

## 结构

| 位置 | 作用 |
| --- | --- |
| `vendor/eframe` | `eframe` 的 API（`App`、`Frame`、`CreationContext`、`NativeOptions`、`run_native`）。非鸿蒙目标原样 `pub use` 官方 crate；`target_env = "ohos"` 时换成自己的实现：XComponent 表面 + EGL/OpenGL ES + `egui_glow`，输入来自 ability 层的回调。 |
| `crates/apex-ohos` | 把 `crates/apex-app/src/main.rs` 编成 HAP 的原生模块（`cdylib`，`libapexdesk.so`），与 `crates/apex-android` 同一个套路。 |
| `crates/apex-app/src/ohos.rs` | NAPI 入口 `#[ability]`：注册 IME/文件选择插件、装日志、起 eframe 循环。 |
| `crates/apex-app/src/{sysclip,file_dialog,media/audio_out}.rs` | 剪贴板、文件对话框、声音输出各自的鸿蒙实现。 |
| `hap/` | HAP 工程（DevEco/hvigor）：AppScope、entry、ArkTS 的 `EntryAbility`、`libapexdesk.so`、ArkTS 能力包。 |
| `script/ohos-*.sh` | 交叉编译、打包、签名、安装。 |

## 渲染与输入

- 窗口是一个 `XComponent`。ability 层把它背后的 `OHNativeWindow` 交给 Rust，
  EGL 以它为原生窗口建 `eglCreateWindowSurface`，GLES 3 上下文交给
  `egui_glow::Painter`（`ShaderVersion::Es300`）。
- 每帧：`egui::Context::run_ui`（调用 `App::logic` 与 `App::ui`）→ 三角化 →
  `paint_and_update_textures` → `eglSwapBuffers`。
- 重绘由 XComponent 的 vsync 回调驱动：egui 要求重绘时，下一帧回调里画一帧。
- 输入：触摸/鼠标/滚轮/键盘/输入法事件分别翻译成 `egui::Event`；坐标从像素
  换算成点（除以系统密度）。软键盘在文本焦点出现时 `attach`、失焦 `detach`，
  光标框随每帧上报，候选窗跟着走。

## 系统能力

- **剪贴板**：`libpasteboard` + `libudmf`，纯文本、HTML、PNG/JPEG/TIFF 图片都能进出。
  ApexDesk 自己的格式（`.docx`/`.xlsx` 数据）留在进程内，等剪贴板里的文本对得上再给回。
- **文件对话框**：走 ArkTS 的文件选择器（`@ohos-rs/ability-plugin-filepicker`），
  异步打开，答案在下一帧取；URI 经 `OH_FileUri_GetPathFromUri` 换成可读路径。
- **声音输出**：`libohaudio` 的 `OH_AudioRenderer`，48 kHz、双声道、S16LE，
  环形缓冲的内容由音频线程拉走。
- **字体**：扫描 `/system/fonts`（HarmonyOS Sans 与各 CJK 字族），
  与 Android 同一条路径。界面启动时预加载 `HarmonyOS_Sans_SC.ttf` 作 Han
  回退，并按语言菜单里各语言的自称文字（Hangul、假名、阿拉伯、泰文等）
  触发 `cjk::update` 的按脚本回退，语言名因此不再显示方框。
- **系统语言与主题**：沙箱不设 `LANG`，能力层的 `preferred_locales()`
  与 `config().color_mode` 分别喂给 `apex_i18n::set_system_locale` 与
  `RawInput::system_theme`，界面语言和深浅色都跟随系统。
- **窗口按钮**：程序自绘标题栏发的 `Minimized`/`Maximized` 视口命令交给
  `openharmony_ability::minimize_main_window` 等能力层窗口动作。
- **输入法**：`@ohos-rs/ability-plugin-ime`。关键一步是入口里调用
  `openharmony_ability::set_global_app(app)`：插件回调通过线程局部的全局 app
  取桥接会话，未发布时每个字符都会以
  `global OpenHarmonyApp unavailable; dropping IME input` 被丢弃。

## 构建

前提：本机已装 `aarch64-unknown-linux-ohos` Rust 工具链、OHOS SDK、ohpm、hvigor。

```sh
script/ohos-build.sh            # cargo build → target-ohos/…/libapexdesk.so
script/ohos-hap.sh              # 暂存 ArkTS 能力包 + hvigor assembleHap
script/ohos-sign.sh             # 有 hap/signing/apexdesk.{p12,cer,p7b} 时签名
script/ohos-install.sh          # hdc 安装并启动
```

**必须用目标默认的链接器**（`aarch64-unknown-linux-ohos-clang`，SDK 里的包装器）。
鸿蒙只允许执行随 HAP 签名过的二进制，而这个包装器带自动签名钩子，cargo 编译出来的
宿主侧 build script 才能被执行；换成裸 `clang` 会在跑第一个 build script 时
报 `Operation not permitted`。

## 签名

设备（HarmonyOS，非 OpenHarmony）只信任华为签发的证书链。SDK 自带的
`OpenHarmony.p12` 能签出结构正确的包，但安装会被
`fail to verify pkcs7 file` 拒收。可用材料有两条路：

1. DevEco Studio 的「自动生成签名」：为 `com.apexdesk.office` 绑定本机 UDID 生成
   `p12/cer/p7b`，把三个文件放到 `hap/signing/` 并改名为 `apexdesk.*`。
2. 已有该 bundle 的签名材料，同样放进 `hap/signing/`。

## Options 菜单的适配

- **渲染器**：只提供 OpenGL ES，保存时强制 `glow`。
- **使用系统标题栏**：鸿蒙窗口由系统管理，该项隐藏。
- **设为默认应用**：桌面系统的文件关联，鸿蒙上显示便携模式的说明文字。
- **朗读**：已接入 Core Speech Kit（`ohos.speak` 桥接插件 + `SpeakPlugin.ets`）。
  设备侧音色 `person 13`（聆小珊）为内置；停止时 `shutdown()` 释放引擎、下次重建，
  否则同一引擎在第二次朗读时不出声。

## 尚未覆盖（需要鸿蒙原生实现）

- **影片与声音的播放**（演示文稿里的媒体）：桌面版用 GStreamer/FFmpeg 解码，
  设备上没有；要做需接 OHOS 的 `OH_AVCodec`/`OH_AVPlayer`。
- **打印**：桌面版调用 `lp`/`lpr`，设备上无 CUPS 客户端；已改为「导出 PDF → Print Kit
  系统打印对话框」（`ohos.print` 插件 + `PrintPlugin.ets`），见上文。
- **文件拖放**：XComponent 无拖放回调。
- **多窗口**（`apexdesk` 的实例转发、把标签页挪到新窗口）在单 HAP 内未启用。
