# 鸿蒙上打印对话框永远没有打印机：打印按钮一直灰着，走不到系统打印页

## 问题描述

在鸿蒙上打开「文件 > 打印」（或 Ctrl+P），打印对话框的打印机一栏固定显示「未找到打印机」，
「打印」按钮始终禁用。用户装了打印机，也无从选择，因为应用根本没打开系统的打印页。

PDF 页签的打印框同样：点「确定」什么都不发生。

## 问题表现

- 文档 / 表格 / 演示文稿：`文件 > 打印` → 打印机一栏显示「未找到打印机。您仍可以导出为 PDF。」，
  「打印」按钮为灰色不可点；只能改用「导出为 PDF」。
- PDF 页签：打印框打印机一栏同样为空，点「确定」后对话框关闭但没有任何打印动作。

## 问题原因

两个因素叠加。

第一，鸿蒙没有给应用读打印机列表的公开接口。SDK 的 `@ohos.print` 只有
`print.print(files: Array<string>, context: Context)` 这一条入口，作用是拉起系统的打印预览页；
打印机由系统页自己列出（本机是 `com.huawei.hmos.spooler` + `cupsd`）。
移植时 `crates/apex-app/src/print.rs` 的 `list_printers()` 因此只能返回空列表，
注释也写明「the system dialog is the choice」。

第二，对话框的界面逻辑是桌面的：`can_print` 要求 `!self.printers.is_empty()`，
PDF 打印框要求 `!b.printer.is_empty()`。列表永远为空，于是打印入口永远不可用，
「系统打印页」这条唯一可走的路被界面本身堵死。

同理，份数与双面在鸿蒙上也由系统页决定，对话框里再放一遍只会是假控件：
用户选 2 份、双面，实际不生效，还可能与应用自己拼版的双面页叠加成错印。

## 解决方案

引入 `PICKS_PRINTER` 常量：鸿蒙为 `false`，其余平台为 `true`。

- 打印机区：鸿蒙上不再等待列表，改为一句说明——「将打开系统的打印页，可在其中选择打印机、份数与纸张」。
- 打印按钮：只在需要选打印机的平台上要求列表非空；鸿蒙上页面数有效即可点。
- 提交时打印机名传空串，`send_to_printer` 的鸿蒙分支本就忽略它，直接交给 `print_pdf`。
- PDF 打印框同样处理；份数与双面控件在鸿蒙上隐藏（它们由系统页决定）。
- 打印完成的提示按打印机名是否为空分流：空名提示「已交给系统的打印页」，避免出现「已发送到 」这种断句。

没有选择「给鸿蒙伪造一个打印机条目」：那会让对话框出现一个不存在的打印机名字，
用户以为选中了某台机器，实际只是占位。说明文字更诚实。

## 修改文件

- `crates/apex-app/src/print.rs` — 新增 `PICKS_PRINTER`；打印按钮不再要求打印机列表非空；打印机/份数区在鸿蒙改为说明文字；双面下拉在鸿蒙隐藏。
- `crates/apex-app/src/pdf_view/print_box.rs` — PDF 打印框同样改为说明文字、允许无打印机名提交、隐藏份数与双面。
- `crates/apex-app/src/app/pdf_tab.rs`、`crates/apex-app/src/app/pdf_task.rs` — 打印机名为空时提示「已交给系统的打印页」。
- `crates/apex-app/i18n/en.txt`、`crates/apex-app/i18n/zh.txt` — 新增 `print.system_page`、`print.handed_over` 两条文案（其余语言回退英文）。

## 验证

- `cargo check -p apex-ohos --target aarch64-unknown-linux-ohos` 通过，只剩既有警告。
- native 模块构建、HAP 打包、覆盖安装均成功。
- 设备侧打印栈确认在运行：`print_service`、`com.huawei.hmos.spooler`（含 `spooler:print`）、`cupsd`，`PrintFramework` 系统能力已注册。
- **未验证**：对话框按钮是否可用、系统打印页是否列出已装打印机，需要人工在设备上点一次打印确认。

## 已知边界

- 勾选「小册子」后应用仍会自己拼双面版式，鸿蒙上需在系统打印页里选「双面」，
  否则每张纸只印一面。这一条与桌面一致，未在本次改动。
- 其它 8 种语言缺这两条新文案，按回退规则显示英文。
