# release 构建把 info 日志也打进设备日志

## 问题描述

鸿蒙侧的系统日志由能力层接管（HAP 的 native 模块没有可捕获的 stderr），日志级别在启动时一次性设定。此前写死为 `log::Level::Info`，release 包在设备上同样输出每条 info 记录。

## 问题表现

- release 包启动后，`hdc hilog` 里每分钟大量 `[apex-ohos]` 开头的 info 记录（帧率、授权、插件注册等）。
- 空闲时也在刷，淹没同 pid 的 warn/error，排障时难以定位。
- 用 `hilog -w` 落盘时分片增长明显。

## 问题原因

`crates/apex-app/src/ohos.rs` 的入口 `openharmony_app` 里：

```rust
openharmony_ability::init_logging(log::Level::Info);
```

级别不区分构建类型。debug 构建需要 info 追踪调用链，release 构建不需要。

## 解决方案

按 `cfg!(debug_assertions)` 选择级别，debug 保留 `Info`，release 提到 `Warn`：

```rust
let max_log_level = if cfg!(debug_assertions) {
    log::Level::Info
} else {
    log::Level::Warn
};
openharmony_ability::init_logging(max_log_level);
```

为什么这样选：

- 用 `debug_assertions` 而不是自造 feature 或环境变量：它由 profile 决定，与「这个包是不是 release」严格一致，不会出现「编了 release 但忘了设环境变量」。
- 上限设成 `Warn` 而不是 `Error`：可恢复的异常（插件注册失败、桥调用被拒）都在 warn，排障需要它们；error 只剩真正的拦截级故障，量太小无法定位。
- 不逐个改调用点的 `log::info!`：级别在记录器入口过滤，调用点保持原样，debug 包的信息完整度不受影响。

## 修改文件

- `crates/apex-app/src/ohos.rs:19-24`：`init_logging` 的级别改为按构建类型选择。

## 验证

- `./packaging/ohos/build.sh --release`：通过，`Finished release profile ... in 31m51s`。
- 设备侧同 pid 过滤 `hdc hilog`：`[apex-ohos]` 的 info 记录 0 条，warn/error 正常输出。
- `./packaging/ohos/build.sh`（debug）：info 记录仍在，调用链可追踪。

## 已知限制

release 包的帧率、重绘原因等调试信息随 info 一起消失。若线上要定位重绘异常，只能临时编 debug 包，不能通过设置开关打开。
