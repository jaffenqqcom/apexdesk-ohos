# 多选文件打开时，对文件所在目录反复发起注定失败的授权

## 问题描述

在 ApexDesk 的「打开」对话框里一次选中多个文件后，日志里会集中出现一批文件授权错误，全部指向这些文件所在的**目录**：

- `file_uri::PersistPermission failed: err=13900001 uri=file://docs/storage/Users/currentUser/Download/com.huawei.hmos.browser`
- `file_uri::ActivatePermission failed: err=13900001 uri=file://docs/storage/Users/currentUser/Download/com.huawei.hmos.browser`

这个目录从来没有被授权过、也不需要被授权，文件本身能正常打开。错误条数随选中文件数线性增长。

## 问题表现

- 选 14 个文件：14 条 `PersistPermission failed` + 28 条 `ActivatePermission failed`，比例 1 : 2。
- 历史一次选 28 个文件：28 条 + 56 条，同样是 1 : 2。
- 同一批日志里每个文件都有 `[apex-ohos] picker uri=... persist=true path=Some("...")`，说明**文件级授权成功、路径正确**，文件照常打开。
- 只在「打开」对话框多选时出现；启动、重启、拖放都不产生。

## 问题原因

三处调用叠加，全部围绕「picker 只授权文件本身」这一事实判断错误：

1. **`crates/apex-app/src/ohos.rs` 的 `files::ask`** 对 picker 返回的每个 URI 调用 `authorize_parent(p)`。该函数（`openharmony-ability-hicodeer/crates/ability/src/file_uri.rs:120`）取文件的**父目录**，对其做 `persist_permission` + `activate_permission`，一次失败打两条日志。
2. **`authorize_for`** 在打开路径时对文件与其父目录各做一次 `ensure_root_authorized`，父目录那次同样必然失败，再打一条。

这两处都源自桌面版的假设：「picker 只给文件，按路径读写还需要目录授权」。桌面上确实成立，因为用户在文件对话框里选过文件夹、目录留下了授权；鸿蒙的 DocumentViewPicker 只授予被选中的文件或文件夹本身，**父目录永远拿不到授权**，所以这两步是注定失败的尝试。

文件能打开，靠的是 `files::ask` 里那次 `persist_permission(uri)`：它把文件自身的 URI 授权持久化（日志里的 `persist=true`），`std::fs` 正是靠这份授权读文件。父目录那次既不必要、也不会成功。

因此这批 error 是纯噪音，不影响功能，但会淹没真正的错误日志，也会让人误以为文件打不开是权限问题。

## 解决方案

删掉对父目录的两次授权尝试，只保留文件本身那次：

- `files::ask`：去掉 `authorize_parent(p)` 调用（3 行）。picker 返回的 URI 已经通过 `persist_permission` 授权到文件/文件夹本身。
- `authorize_for`：去掉对父目录的 `ensure_root_authorized`，只保留文件本身那次（3 行）。
- 同步改正两处文档注释，说明「picker 只授权文件自身，不申请第二份授权」。

关键判断：

- **不选「把失败日志降级成 warn」**：这两次调用本身没有存在价值，删掉比降级彻底；降级只是让噪音变小声。
- **不动 `persist_permission(uri)`**：它才是让文件可读的那一步，是功能所必需。
- **不动能力层的 `authorize_parent`**：它是能力层的公共 API，保留；本仓库已无调用方。

## 修改文件

- `crates/apex-app/src/ohos.rs`：`files::ask` 删除 `authorize_parent(p)` 及其注释；`authorize_for` 删除父目录的 `ensure_root_authorized`；两处文档注释同步改正。
- `crates/apex-app/src/ohos.rs`：`authorize_for` 的 info 日志改为「asked to re-activate」措辞。`ensure_root_authorized` 成功与失败都返回原路径，调用方分辨不出结果，原措辞「re-activated」在失败时与事实相反，正是它掩盖了这个问题。

## 验证

- `./packaging/ohos/build.sh`：`Finished dev profile in 34.90s`，仅 2 个既有 warning（`libc::time_t` 弃用），与本次改动无关。
- `./packaging/ohos/hap.sh --debug` + `./packaging/ohos/install.sh`：`BUILD SUCCESSFUL`，覆盖安装并启动成功。
- 设备实测（修复后）：在「打开」里多选 5 个 `.docx` / `.doc` 文件，日志为 `picker uri=... persist=true path=Some("/storage/Users/currentUser/Download/com.huawei.hmos.browser/sample1.docx")`，`file_uri` 相关日志 **0 条**（persist 失败 0、activate 失败 0）。
- 修复前同一操作（14 个文件）实测为 14 条 persist 失败 + 28 条 activate 失败，可作为对照。
- 重启应用后（新进程）：`file_uri` 0 条、`[apex-ohos]` 的 warn/error 0 条、无 panic / cppcrash。
- **未验证**：保存路径（`Kind::Save`，picker 选文件夹）本轮没有重新实测。分析上目录授权由 `persist_permission(uri)` 直接给出，删除父目录那次不影响写入。
- 日志措辞修正后再次 `./packaging/ohos/build.sh`：`Finished dev profile in 22.49s`，仍只有那 2 个既有 warning。
- **未解决**：`ensure_root_authorized` 的返回值无法区分「不需要授权」「授权成功」「授权失败」，所以 `authorize_for` 仍无法在失败时留下 warn。要让失败可分辨，需要能力层把返回类型改成 `Option`，属另一个仓库的 API 变更，本次未做。
