# 鸿蒙打印：临时 PDF 在系统打印页读取之前就被删掉了

## 问题描述

打印时应用把内容写成一份临时 PDF 再交给系统打印页。原来的实现里，
这份文件在「移交」这个函数返回后立刻被删除，而移交本身是异步的，
系统打印页真正去读文件时它已经不存在了。

## 问题表现

- 打印动作看起来成功（没有报错），但系统打印页拿不到内容：预览空白或直接失败。
- 因为上一条问题（打印按钮永远禁用）挡在前面，这个缺陷此前没有暴露出来。

## 问题原因

`crates/apex-app/src/print.rs` 的 `print()`：

```rust
let r = send_to_printer(printer, copies, sides, &path);
apex_fs::remove_file(&path).ok();
```

`send_to_printer` 的鸿蒙分支调用 `crate::ohos::print_pdf(path)`，后者只是起一个线程再立即返回：

```rust
std::thread::Builder::new().name("print-dialog".into()).spawn(move || { ... })?;
Ok(())
```

于是主线程在几微秒内就走到了 `remove_file`，而后台线程此时还没把 URI 交给系统页。
另外临时文件名固定为 `document.pdf`，连续打印两次会互相覆盖。

## 解决方案

- 鸿蒙分支的临时文件名带上 `random_token()`，两次打印不冲突。
- `print()` 不再在鸿蒙上删除文件；删除移到 `print_pdf` 的后台线程，
  等系统打印页关闭（桥调用返回）之后再做，删除失败只记一条 warn。
- 移交没起来（线程创建失败等 `Err`）时，仍由 `print()` 当场清理，避免留下孤儿文件。

没有选择「让 `print_pdf` 同步等待」：桥的应答在 UI 线程，帧线程等待会冻结窗口，
打印页可能一开就是几分钟。

## 修改文件

- `crates/apex-app/src/print.rs` — 鸿蒙分支的临时 PDF 用随机文件名；`print()` 在鸿蒙上不再删除，失败路径才删。
- `crates/apex-app/src/ohos.rs` — `print_pdf` 在桥调用返回（系统打印页关闭）后删除临时文件，失败记 warn。

## 验证

- `cargo check -p apex-ohos --target aarch64-unknown-linux-ohos` 通过。
- native 构建与 HAP 打包成功。
- **未验证**：系统打印页能否读到文件并完成一次打印，需要人工在设备上确认。
