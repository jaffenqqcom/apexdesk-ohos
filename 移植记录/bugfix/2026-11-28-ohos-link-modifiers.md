# Ctrl+点击链接无效，右键打开网页只启动浏览器

## 问题描述

文档里的 http 超链接，按住 Ctrl 点击没有任何反应；右键菜单里的「打开链接」会启动浏览器，但浏览器不导航到那个地址；文档内的书签链接同样点不动。三个现象同时出现，且只在 OHOS 上有。

## 问题表现

- Ctrl+点击正文里的 https 链接：无反应，也不弹任何提示。
- 右键链接 → 打开：浏览器被启动，停在新标签页或首页，地址栏不是那个链接。
- Ctrl+点击文档内链接（书签 / 交叉引用）：不跳转。
- 同一份文档在桌面上正常。
- 顺带的现象：Shift+点击选字、Ctrl+A / Ctrl+F 也都不起作用，但 Ctrl+C / Ctrl+V 是好的。

## 问题原因

两个独立的原因，一个在修饰键，一个在 url 插件。

**一、OHOS 后端从不发 `ModifiersChanged`**

egui 的 `InputState.modifiers` 只在收到 `Event::ModifiersChanged` 时更新（`egui/src/input_state/mod.rs:431`）；`Event::Key` 只用来维护 `keys_down`，不改修饰键状态。

OHOS 后端的 `key()` 更新了一个局部 `Modifiers` 变量，随后只把它塞进 `Event::Key { modifiers }`，从未发出 `ModifiersChanged`。于是 egui 眼里的修饰键永远是默认值（全 false）：

- `crates/apex-app/src/doc_view.rs:2799` 的 Ctrl+点击条件 `ui.input(|i| i.modifiers.command)` 永不成立
- Shift+点击、Ctrl+A / Ctrl+F 走的是同一个 `i.modifiers`，一并失效
- Ctrl+C / Ctrl+V 却正常，因为那两处用的是 `key()` 里的**局部** `modifiers`（`vendor/eframe/src/ohos/input.rs` 的粘贴、复制分支），这也解释了为什么现象看起来只是「链接点不动」

`mouse()` 有同类的第二个缺口：它用设备给出的修饰键快照覆盖局部状态，而设备报 0 时无法区分「没按修饰键」和「这次没报」，直接清零会把键盘刚按下的 Ctrl 抹掉。

**二、url 插件走的是 App Linking 入口**

`plugins/url/src/main/ets/UrlPlugin.ets` 对非 mailto 的地址调用 `abilityContext.openLink(url)`。`openLink` 的语义是「打开 App Linking 链接」，只解析在 `module.json5` 里注册过域名的应用；普通 https 地址走它只会把浏览器拉起来，地址不跟着走。

## 解决方案

**修饰键**：`key()` 在匹配完修饰键之后比较前后状态，有变化就补一条 `Event::ModifiersChanged`，并放在 `Event::Key` 之前，让这一帧的按键看到新的状态。`mouse()` 只在设备报的修饰键非零时才更新局部状态——「什么都没按」这件事交给键盘的抬起事件去说。

**网页**：改为 `startAbility` 的隐式 want：

```
{ action: "ohos.want.action.viewData", entities: ["entity.system.browsable"], uri: url }
```

mailto 保持 `ohos.want.action.sendToData` 不变。

关键判断：

- **补 `ModifiersChanged` 而不是在每个调用点改成别的判断**：桌面后端就是通过 `RawInput.max_texture_side` 之外的同一个 `ModifiersChanged` 通道传修饰键的（`vendor/egui-winit/src/lib.rs:190`），OHOS 只是漏了这一步，补上即可让所有依赖 `i.modifiers` 的功能一起恢复。
- **不去改文档里的链接判断**：判断本身是对的，错的是平台没把状态送到。
- **不用 `openLink`**：它的语义是 App Linking 解析，不是「用浏览器打开这个网址」，换成隐式 want 才是标准做法。

## 修改文件

- `vendor/eframe/src/ohos/input.rs`：`key()` 在修饰键状态变化时发出 `ModifiersChanged`；`mouse()` 只在设备报了非零修饰键时更新，避免把键盘按下状态清掉。
- `openharmony-ability-hicodeer/plugins/url/src/main/ets/UrlPlugin.ets`：网页改用 `startAbility` + `viewData` + `entity.system.browsable`，mailto 仍走 `sendToData`。

## 验证

- `./packaging/ohos/build.sh`：通过，仅 2 个既有 warning。
- `./packaging/ohos/hap.sh --debug` + `./packaging/ohos/install.sh`：打包与覆盖安装成功，应用启动。
- 设备实测三个场景：Ctrl+点击 http 链接打开浏览器并导航；右键「打开链接」同样导航；Ctrl+点击文档内链接跳转。三项均正常（用户确认「都好了」）。
- 同一处修复让 Shift+点击选字、Ctrl+A / Ctrl+F 恢复，未单独逐项复测。
