# 重启后选项里配置的文件夹读不了

## 问题描述

选项里配置的模板目录、构件库、词典目录、证书根目录、受信任位置，重启应用后读写报 `Operation not permitted`。最近文件列表里的单个文件反而能打开。

## 问题表现

- 重启后词典页显示空列表，构建块/模板不出现。
- 手动打开这些目录下的文件时报 `Operation not permitted (os error 1)`。
- 同一进程内重新在选项里选一次目录就恢复正常，再重启又坏。

## 问题原因

鸿蒙 FileAccessFramework 的授权分两步：

1. **固化（persist）**：用户在选择器里授权目录时，系统把 URI 记进 `PersistPermission`，跨重启保留。
2. **激活（activate）**：新进程要用这个 URI，必须调 `OH_FileShare_ActivatePermission` 激活一次，进程内才生效。

应用侧只做了第 1 步和「打开单个文件」时的第 2 步：

- `crates/apex-app/src/app.rs` 的 `open_path` 开头会 `authorize_for(file)`，所以最近文件能打开。
- 但选项里的五个目录 + `trusted_locations` 只在选择时授权过，启动时没人重新激活 → `std::fs` 按路径打开时 EPERM。

这不是「授权只在当次进程有效」——授权本身是永久的，缺的只是每次启动的那一次激活。

## 解决方案

启动时、创建窗口之前，对配置里的每个目录调用一次 `ensure_root_authorized`（内部就是 `path_to_uri` + `activate_permission`）：

```rust
fn restore_folder_grants(settings: &crate::settings::Settings) {
    let folders = [
        &settings.templates_folder,
        &settings.building_blocks_folder,
        &settings.library_folder,
        &settings.dictionaries_folder,
        &settings.cert_roots,
    ];
    for folder in folders {
        let folder = folder.trim();
        if folder.is_empty() { continue; }
        log::info!("[apex-ohos] restoring the grant of {folder}");
        let resolved = openharmony_ability::ensure_root_authorized(folder);
        log::debug!("[apex-ohos] the grant of {folder} resolves to {}", resolved.display());
    }
    for folder in &settings.trusted_locations {
        log::info!("[apex-ohos] restoring the grant of {}", folder.display());
        let resolved = openharmony_ability::ensure_root_authorized(&folder.to_string_lossy());
        log::debug!("[apex-ohos] the grant of {} resolves to {}", folder.display(), resolved.display());
    }
}
```

为什么这样选：

- 只激活、不重新 persist：固化已经在用户选择目录时完成，应用不需要再存一份 path→URI 清单（第二份真源，会和系统状态漂移）。
- 空串跳过：未配置的目录是很常见状态，不能因为一个空路径失败就中断整轮。
- 返回的 `PathBuf` 打到 debug：`ensure_root_authorized` 不返回 `Result`，被拒时把入参原样返回；比对入参与返回值就能看出激活是否生效，不需要改能力层。
- 放在 `Settings::load()` 之后、`run_native_with_app` 之前：此后的所有读取（词典扫描、模板加载）都在授权之后。

## 修改文件

- `crates/apex-app/src/ohos.rs`：新增 `restore_folder_grants`，在 `openharmony_app` 里于加载设置之后调用。

## 验证

- `./packaging/ohos/build.sh`：通过。
- 设备上配置词典目录 → 重启 → 词典正常加载、可以进行拼写纠正（用户确认）。
- 重启后模板目录、构件库同样可读。

## 已知限制

- 目录被用户在系统里删掉、或授权被系统回收时，`ensure_root_authorized` 只是静默返回原路径，启动不会报错，要等到真正读取时才失败。
- `trusted_locations` 是 `PathBuf`，非 UTF-8 路径经 `to_string_lossy` 后可能与原文不一致；鸿蒙的 `/storage/Users/` 路径都是 UTF-8，实际不会触发。
