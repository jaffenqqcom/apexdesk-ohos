# 最近文件列表里的文件重启后打不开

## 问题描述

通过「打开方式」或拖入窗口打开的文件能正常读取，也会进入最近文件列表；应用重启后从最近列表点同一个文件，报 `Operation not permitted`，打不开。

## 问题表现

- 报错原文：`无法打开"Cargo.toml"：Operation not permitted (os error 1)`
- 复现步骤：用「打开方式」打开 `/storage/Users/currentUser` 下的任意文件 → 关闭并重启应用 → 从最近文件列表点该文件。
- 频率：必现。

## 问题原因

鸿蒙 FileAccessFramework 的授权是 URI 级，进程结束后失效，重启后必须用 `OH_FileShare_ActivatePermission` 重新激活。当前实现的固化与激活分成两段：

- 固化（persist）发生在首次打开时。能力层 `path_from_uri()` 在把 URI 转成路径之前先调 `persist_permission(uri)`；拖入（`crates/apex-app/src/ohos.rs:50`）、打开方式（同文件 `61` 行）、系统选择器（同文件 `278-279` 行）三条链路都会走到它。所以文件自己的授权记录一直在系统侧，跨重启有效。
- 重新激活（activate）由 `crates/apex-app/src/ohos.rs::authorize_for` 负责，触发点是 `crates/apex-app/src/app.rs:605`（`open_path` 开头，`#[cfg(target_env = "ohos")]` 门控）。旧实现只激活**父目录**：`ensure_root_authorized(parent)`。

父目录从来没有被系统授予过（picker 只授单文件，应用自行对任意父目录调用 persist 会被拒），因此父目录的 `path_to_uri` + `activate_permission` 必然失败，`std::fs` 按路径打开文件时仍然是 EPERM。

结论：缺的不是存储，而是重启后对**文件自身 URI** 的那一次激活。

## 解决方案

关键判断：重启后要激活的是文件自己的授权，不是它所在目录。

改动前后对比：

```rust
// 前
let _ = openharmony_ability::ensure_root_authorized(parent);

// 后
let _ = openharmony_ability::ensure_root_authorized(file);
if let Some(parent) = path.parent().and_then(|p| p.to_str()) {
    let _ = openharmony_ability::ensure_root_authorized(parent);
}
```

为什么这样选：

- 不新增存储：系统的 `PersistPermission` 就是授权固化，应用侧再存一份 path→URI 清单属于第二份真源，除非反算不可靠才需要。
- 不改能力层：`ensure_root_authorized` 已经是公开 API，内部就是 `path_to_uri` + `activate_permission`，语义正好是「按路径把授权激活」。它只 activate 不 persist，恰好符合「固化已在打开时完成」。
- 保留父目录调用：给「保存/新建」走的目录授权留兜底，失败也无副作用（内部有 `/storage/Users/currentUser` 前缀判断，沙箱路径直接返回）。

## 修改文件

- `crates/apex-app/src/ohos.rs`：`authorize_for` 增加对文件自身路径的激活，父目录激活保留为兜底；路径非 UTF-8 时改为 `warn` 后返回；日志合并成一条。

## 验证

- `./packaging/ohos/build.sh`：通过，`Finished dev profile ... in 31.75s`。
- `./packaging/ohos/hap.sh`：成功，`BUILD SUCCESSFUL in 26s`。
- `./packaging/ohos/install.sh`：覆盖安装成功，`install bundle successfully`，应用启动正常。
- 未验证：重启应用后从最近文件列表点该文件能否真正打开（需要在设备上手工点一次）。若仍报 EPERM，说明 `OH_FileUri_GetUriFromPath` 反算出的 URI 与当初 persist 的原始 URI 不一致，那时才需要在 `ohos.rs` 内补一份 path→URI 清单（仍只动这一个文件）。

## 已知限制

`ensure_root_authorized` 只做 activate、不做 persist，且失败时静默返回原路径，适配层无法判断成败，因此日志只能记录「发起过激活」。这一层若要可观测，需要能力层返回 `bool` 或打失败日志；本次按要求未改能力层。

编辑后保存回原文件仍受目录授权限制：通过打开方式/拖入打开的文件只有文件级授权，写回失败时仍要走「另存为」，本次不涉及。
