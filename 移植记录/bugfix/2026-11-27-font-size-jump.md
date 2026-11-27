# 启动后界面字号突然变大

## 问题描述

ApexDesk 鸿蒙版启动后，界面字号与控件尺寸会偶发整体跳变一次，表现为「字突然变大」，不是逐帧渐变，而是某一刻一次性变化。重启后不一定复现。

## 问题表现

- 无报错、无崩溃，日志里也没有异常。
- 触发条件是应用收到一次系统配置更新：切前后台、修改系统字体大小、修改显示分辨率、接入外接屏都会触发。
- 跳变后整窗文字与控件同步缩放，不是个别控件错位。

## 问题原因

pixels per point（下称 ppp）在两处取自不同数据源，位置都在 `vendor/eframe/src/ohos/mod.rs`：

- 启动时，`Runner::new` 用 `native.scale()`，它落到 `OH_NativeDisplayManager_GetDefaultDisplayScaledDensity()`。SDK 头文件 `oh_display_manager.h` 对该函数的定义是「字体的缩放系数」，即 `densityPixels × fontSizeScale`，含系统字体缩放。
- 配置更新时，`Event::ConfigChanged` 用 `config.screen_density as u32 / 160.0`。`Configuration.screenDensity` 是 DPI 档位，`ScreenDensity` 只认 120 / 160 / 240 / 320 / 480 / 640，其余一律 `NoSet = 0`；它既不含字体缩放，也不保证等于真实 `densityPixels`（后者是 0.5~4.0 的实数）。

两者不相等时，ppp 被改写成另一个值，egui 按新 ppp 重排整个窗口。实测参考：本机启动日志为 `GL ready: OpenGL ES 3.2 B312 / Maleoon 916B (3120x1880, 2.21x)`，即 ppp = 2.21；如果 `screenDensity` 报 320，更新后变成 2.0，跳变约 10%。

## 解决方案

关键判断：ppp 只能有一个来源，就是系统缩放密度。

改动前后对比：

```rust
// 前
let dpi = config.screen_density as u32;
let ppp = if dpi == 0 { self.pixels_per_point } else { dpi as f32 / 160.0 }.max(1.0);

// 后
let scaled = self.native.scale();
let ppp = if scaled > 0.0 { scaled } else { self.pixels_per_point };
```

为什么不选其它做法：

- 用 `screen_density / 160.0 * font_size_scale` 校正：仍然受 DPI 档位取整影响（320 对应 2.0，而实际 `densityPixels` 是 2.21），根因没解决。
- 单独监听系统字体变化事件：等于再加一份状态，且覆盖不了分辨率与多屏变化。

附带改动：跳变阈值从 `f32::EPSILON` 提为命名常量 `PPP_CHANGE_THRESHOLD = 0.01`，避免浮点噪声触发全窗重排，也避免魔鬼数字。

## 修改文件

- `vendor/eframe/src/ohos/mod.rs`：新增 `PPP_CHANGE_THRESHOLD` 常量；`Event::ConfigChanged` 改用 `native.scale()`，ppp 真变化时记 `info`（带 `screen_density` 与 `font_size_scale`），未变化时记 `debug`。

## 验证

- `./packaging/ohos/build.sh`：通过，`Finished dev profile ... in 31.75s`。
- `./packaging/ohos/hap.sh` + `./packaging/ohos/install.sh`：打包、覆盖安装、启动均成功。
- 设备日志：`[apex-ohos] GL ready: ... (3120x1880, 2.21x)`，ppp 与系统缩放密度一致。
- 未验证：在设备上实际调整系统字体大小，确认界面跟随且不再跳变；以及 `GetDefaultDisplayScaledDensity` 在 fontScale 变化后是否立即返回新值。若它不更新，表现会是「不跟随系统字体」，而不是跳变。

## 风险

`default_display_scaled_density()` 内部是 `assert_eq!(ret, 0)`（能力层 `ohos-display-binding` 的实现）。本次改动把它从「启动时调用一次」变成「每次配置更新都调用」，display manager 服务异常时会 panic。这是能力层既有写法，本次未改；若要收敛，应在能力层把断言改为返回 `Option`。
