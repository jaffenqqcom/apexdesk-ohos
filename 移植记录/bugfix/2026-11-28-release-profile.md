# release 编译参数与 hicodeer 不一致

## 问题描述

apexdesk 的 release 用 fat LTO，编译慢、内存占用高；与同机移植的 hicodeer 参数不同，两个工程的产物在体积与可读性上没法横向比较。

## 问题表现

- `./packaging/ohos/build.sh --release` 约 31 分 51 秒。
- 产物里没有行号表，崩溃栈只有地址。
- 二进制里带着本机的 checkout 路径。

## 问题原因

- 根 `Cargo.toml` 的 `[profile.release]` 是 `lto = "fat"`、`opt-level = 3`，没有 `debug`。
- `packaging/ohos/build.sh` 没有设置 `RUSTFLAGS`，也没有为 release 覆盖 `codegen-units`。
- hicodeer 的实际做法是：`debug = "limited"`、`lto = "thin"`、`codegen-units = 1`（脚本在 release 时覆盖为 2，因为 cg=1 在本机内存下编不过）、`RUSTFLAGS` 带路径重映射。

## 解决方案

`[profile.release]` 改为与 hicodeer 一致：

```toml
debug = "limited"
lto = "thin"
codegen-units = 1
```

`packaging/ohos/build.sh` 增加：

```sh
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$PWD=/src"
if [ "$EXTRA" = "--release" ]; then
    export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=2
fi
```

关键判断：

- **保留 `panic = "unwind"`**：PDF 渲染器对坏文件的 panic 需要 `catch_unwind` 兜住，换 `abort` 会让整个程序退出。
- **保留 `strip = true`**：与 hicodeer 在打包阶段 strip 等价，`debug = "limited"` 的行号表在打包时被去掉。
- **不加 `-A warnings`**：hicodeer 原脚本有这一项，会把所有编译警告静音；两套脚本都已去掉，只保留路径重映射。

## 修改文件

- `Cargo.toml`：`lto` fat → thin，新增 `debug = "limited"`，去掉显式的 `opt-level = 3`（release 默认即 3）。
- `packaging/ohos/build.sh`：新增 `RUSTFLAGS` 路径重映射；release 时覆盖 `codegen-units = 2`。

## 验证

- `./packaging/ohos/build.sh --release`：通过，`Finished release profile [optimized + debuginfo] target(s) in 22m 20s`（此前 fat LTO 31m51s）。
- 实际传给 rustc 的参数：`-C opt-level=3 -C lto=thin -C codegen-units=2 -C debuginfo=1 -C strip=symbols`。
- 产物 57 MB（带行号表，打包时 strip）；`strings` 中本机路径已消失。
- 设备上以 release 包覆盖安装：启动正常，`[apex-ohos]` 的 info 日志不再输出（release 只到 warn）。
- 移除 `-A warnings` 后 debug 构建重新出现既有警告（`libc::time_t` 弃用等），确认警告未被静音。

## 已知限制

- `codegen-units = 2` 是脚本对「Cargo.toml 写 1 但本机内存不足」的妥协；换一台内存更大的机器可以直接用 1。
- `debug = "limited"` 让 `.so` 比原来大 16% 左右，打包 strip 后进入 HAP 的体积不受影响。
