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
| `packaging/ohos/hap/` | HAP 工程（DevEco/hvigor）：AppScope、entry、ArkTS 的 `EntryAbility`、`libapexdesk.so`、ArkTS 能力包。 |
| `packaging/ohos/` | 交叉编译、打包、签名、安装，与 `packaging/android`、`packaging/macos` 同一套格局。 |

## 渲染与输入

- 窗口是一个 `XComponent`。ability 层把它背后的 `OHNativeWindow` 交给 Rust，
  EGL 以它为原生窗口建 `eglCreateWindowSurface`，GLES 3 上下文交给
  `egui_glow::Painter`（`ShaderVersion::Es300`）。
- **EGL 上下文由宿主自建，是有意为之**：ability 层只交 surface 句柄与 XComponent
  事件，不封装 EGL——上下文与宿主的渲染栈绑死（这里是 `egui_glow`，hicodeer 是
  wgpu），放进能力层会把两套渲染栈强行统一。与能力层的日志、音频输出不同，那两项
  与画法无关。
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
- **输入法事件协议**：输入法的 `insertText` 必须转成 `Event::Ime(Commit)`，
  `setPreviewText` 转成 `Event::Ime(Preedit)`，`finishTextPreview` 发一个空
  `Preedit` 清掉标记文本。若把 `insertText` 当成普通 `Event::Text`，中文
  永远上不了屏，只剩裸字母——ApexDesk 的文档、演示、文本框编辑器都按
  `Event::Ime` 处理中文。
- **自绘编辑器要上报 IME 位置**：后端只在本帧出现 `platform_output.ime` 时
  才拉起输入法（桌面 `egui-winit` 的 `allow_ime = ime.is_some()` 同理）。
  `doc_view.rs`、`vtext.rs`、`shape_text.rs` 都写了 `o.ime = Some(IMEOutput)`，
  演示文稿过去漏了，所以只有它打不了中文；补在 `slides_view/typing.rs` 的
  `paint_caret` 里，用光标的屏幕矩形。
- **焦点抖动宽限**：自绘编辑器会间歇性报「失去文本焦点」，后端因此每帧
  attach/detach 软键盘，候选窗被反复冲掉。`vendor/eframe/src/ohos/mod.rs` 的
  `IME_GRACE` 让键盘在焦点闪断后保持 1.5 秒，超时才收起。
- **软键盘活跃期间不要用键码合成文本**：输入法接管按键时字符经 `insertText`
  到达；若同一条 `KeyEvent` 又被 `text_of` 转成 `Event::Text`，拼音的第一个
  字母会先插进文档或单元格，随后中文再提交一次。用 `ImeStatusEvent` 的
  `Show`/`Hide` 维护 `IME_ACTIVE`，活跃期间只发 `Key`、不发文本来字符，
  与 `egui-winit` 在 IME 激活后的做法一致。
- **窗口失去焦点会丢掉输入会话，且没有任何通知**：切走再回来，系统会话已断而
  `ime_shown` 仍是 true，后端于是再也不请求 attach，键盘再也弹不出来。
  `LostFocus` 复位键盘状态、`GainedFocus` 重新绑定；失焦期间不请求 attach
  （那时系统虽回 `accepted=true` 却不显示键盘，会把状态又带偏），用
  `window_focused` 门禁；attach 回 `accepted=false` 也算没绑上，按 500ms 节流重试。
- **attach 之后必须重发一次光标框**：请求键盘与发送光标框在同一帧，而 attach 是
  异步的，先发的那次 `update_cursor` 会被拒；此后 `ime_rect` 已缓存、只有光标
  移动才重发，首次弹出时候选窗就停在默认位置。attach 成功后置
  `ime_reposition`，下一帧清空缓存重发一次。
- **没有光标上报时不要用表面原点代替**：单元格选中时并不产生
  `platform_output.ime`，早先的兜底会在 `(0,0)` 造一个光标框，候选窗因此开在
  左上角。改为沿用上一帧真正发出去的框；表格另在绘制时把选中格矩形上报为 IME
  位置（`sheet_view.rs`），编辑器打开后由 `TextEdit` 覆盖成精确光标。
- **`on()` 必须在 attach 之后调用**：SDK 文档说预览文本要在 attach 前订阅，但
  `InputMethodController.on(...)` 在未绑定时直接抛
  `input method client detached. need to be attached first`——十个重试全失败、
  输入法完全不弹。顺序只能保持 attach → `registerCallbacksOnce()`。
- **表格也要把组合字符当成开始编辑**：`sheet_view.rs` 的「选中后直接打字进入
  编辑」只认 `Event::Text`，而中文走 `Event::Ime(Commit)`，所以单击选中后打
  中文没有反应、必须双击。补上 `Commit` 分支，并把两者一起从事件队列摘掉以免
  重复输入。
- **公共目录不能靠 picker 的单文件授权**：`file://docs/…` 是文件访问框架的虚拟视图，
  授权只在 ArkTS 的 `fs`（FileAccessFramework）里生效；Rust 侧原生 `open()` 直连内核，
  沙箱只认「目录级授权」。实测 `PersistPermission` 对单个文件返回 true，
  但 `File::create` 仍报 `Operation not permitted (os error 1)`；再试着给父目录补授权
  会被系统拒（`13900001`），因为用户只授权了那一个文件。hicodeer 能按路径访问，
  是因为它让用户选的是**文件夹**。所以新建笔记本/数据库改成「选文件夹」，
  文件名由程序给（`note_tab.rs`、`db_tab.rs` 的 OHOS 分支）。
- **授权随进程结束失效**：picker 的授权只在当次进程内是热的，重启后要重新
  `ActivatePermission`。`App::open_path` 现在对父目录调 `ensure_root_authorized`
  （`path_to_uri` + `activate_permission`），与 hicodeer `Setup.ets` 的
  `HomeDirectory.resolveExisting` 是同一步骤；少了它，首页「最近打开」一重启就全是
  `EPERM`。
- **未验证**：输入法是否真的发送 `setPreviewText`。日志里从未出现
  `PreviewEvent`，即拼音组合串不会被投递到应用，候选条是输入法自己的窗口；
  `PreviewEvent` 的转发链路已打通（含 UTF-16 到字符索引的换算），但没有实测数据。

## 构建

前提：本机已装 `aarch64-unknown-linux-ohos` Rust 工具链、OHOS SDK、ohpm、hvigor。

```sh
packaging/ohos/build.sh         # cargo build → target/aarch64-unknown-linux-ohos/…/libapexdesk.so
packaging/ohos/hap.sh           # 暂存 ArkTS 能力包 + hvigor assembleHap
packaging/ohos/sign.sh          # 有 packaging/ohos/hap/signing/apexdesk.{p12,cer,p7b} 时签名
packaging/ohos/install.sh       # hdc 安装并启动
```

图标从 `packaging/linux/apexdesk.svg` 派生：背景层是同一份蓝绿渐变铺满，前景层是该 SVG 去掉背景矩形后的图形，
两份都用 `resvg` 渲染成 1024×1024；整份 SVG 渲染成 1024×1024 的 `app_icon.png` 和 144×144 的 `startIcon.png`。四张图分别放进 `packaging/ohos/hap/AppScope/resources/base/media/` 与
`packaging/ohos/hap/entry/src/main/resources/base/media/`，两处必须一致，`layered_image.json` 把前两层声明为分层图标。

**必须用目标默认的链接器**（`aarch64-unknown-linux-ohos-clang`，SDK 里的包装器）。
鸿蒙只允许执行随 HAP 签名过的二进制，而这个包装器带自动签名钩子，cargo 编译出来的
宿主侧 build script 才能被执行；换成裸 `clang` 会在跑第一个 build script 时
报 `Operation not permitted`。

## 签名

设备（HarmonyOS，非 OpenHarmony）只信任华为签发的证书链。SDK 自带的
`OpenHarmony.p12` 能签出结构正确的包，但安装会被
`fail to verify pkcs7 file` 拒收。可用材料有两条路：

1. DevEco Studio 的「自动生成签名」：为 `com.apexdesk.office` 绑定本机 UDID 生成
   `p12/cer/p7b`，把三个文件放到 `packaging/ohos/hap/signing/` 并改名为 `apexdesk.*`。
2. 已有该 bundle 的签名材料，同样放进 `packaging/ohos/hap/signing/`。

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
