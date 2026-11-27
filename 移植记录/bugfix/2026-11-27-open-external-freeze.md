# 点「下载词典」没有反应，随后整个窗口卡死

## 问题描述

选项 → 词典 → 「下载词典」按钮，按下后界面无任何变化；过一会儿窗口失去响应（系统弹出应用无响应提示）。

## 问题表现

- 点击瞬间无反馈，链接没有在浏览器里打开。
- 约十几秒后窗口不再响应输入，鼠标移动也不再触发重绘。
- 日志里没有 `the system opened …` 也没有 `refused`，即桥调用没有返回。

## 问题原因

「下载词典」走的是通用的 `crates/apex-app/src/common.rs::open_external`。鸿蒙分支原来没有实现，落到了 `xdg-open` 的 `Command` 分支（系统里没有这个程序，但更早的版本会先被别的原因拦住）。补上能力层实现后，第一版是直接在 UI 线程里等待桥调用：

```rust
// 错误写法：在帧线程上等
files::run_future(async move { app.open_url(url).await })
```

能力层的桥调用是一问一答：Rust 侧把请求投给 ArkTS，ArkTS 的回复在**同一个 UI 线程**上投递回来。帧线程在 `run_future` 里 `park()` 等回复，而回复永远排不到这个线程 → 自锁。窗口的 vsync 回调也在这个线程上，于是整个窗口冻结。

这与打印、朗读早先踩的是同一个坑：能力层的请求从帧线程发出时，等待必须挪到别的线程。

## 解决方案

鸿蒙分支转交后台线程，帧线程只负责「发起」：

```rust
let spawned = std::thread::Builder::new().name("open-external".into()).spawn(move || {
    let result = if is_url {
        files::run_future(async move { app.open_url(url).await })   // UrlExt::open_url
    } else {
        files::run_future(async move { app.open_file(path).await }) // OpenBySysExt::open_file
    };
    match result {
        Ok(()) => log::info!("[apex-ohos] the system opened {target}"),
        Err(e) => log::warn!("[apex-ohos] the system refused to open {target}: {e}"),
    }
});
```

配套的三点：

- 入参校验在帧线程先做：空串、既不是 URL 也不是绝对路径的一律拒绝并 `warn`，不浪费一个线程。
- URL 与文件分两条能力层插件：`plugin-url` 的 `UrlExt::open_url`、`plugin-openbysys` 的 `OpenBySysExt::open_file`。鸿蒙没有统一的 `xdg-open`，浏览器与「用系统程序打开」是两个不同的系统意图。
- 两个插件在 `openharmony_app` 里注册，与 ArkTS 侧 `bridgePlugins` 一一对应；不一致会在 `run_loop` 启动时 abort。

为什么不用 `spawn_ime` 那套 `spawn` 助手：那个助手绑定 `ImeClient`，签名不通用；这里只需要一个普通线程，重复几行比硬套参数更清楚。

## 修改文件

- `crates/apex-app/src/ohos.rs`：新增 `pub fn open_external(target: &str) -> bool`，后台线程 + 两条插件链路。
- `crates/apex-app/src/common.rs`：`open_external` 增加 `#[cfg(target_env = "ohos")]` 分支转交，并把 `allow(unreachable_code)` 扩到 ohos。
- `crates/apex-ohos/Cargo.toml`：新增 `openharmony-ability-plugin-url`、`openharmony-ability-plugin-openbysys`。
- `packaging/ohos/hap/entry/src/main/ets/entryability/EntryAbility.ets`：注册 `UrlPlugin`、`OpenBySysPlugin`。

## 验证

- `./packaging/ohos/build.sh`：通过。
- 设备上点「下载词典」：浏览器打开词典下载页，窗口保持响应，日志出现 `the system opened https://…`。
- 点帮助菜单里的链接、文件类型「用其他程序打开」：同样正常。

## 已知限制

调用是「发起即返回」：`open_external` 返回 true 只代表线程起来了，不代表系统真的打开了。真要判断成败只能等日志里的 `opened` / `refused`，UI 层拿不到结果。
