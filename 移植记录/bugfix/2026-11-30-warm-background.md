# 页面底色纯白刺眼：新增「暖色背景」选项

## 问题描述

文档、表格与 PDF 的页面底色一直是纯白 `#FFFFFF`。在亮度较高的屏幕上，大面积纯白很刺眼，
长时间阅读容易疲劳。用户希望能把纸色调得柔和一些，且这个偏好要能自己开关。

## 问题表现

- Word / Excel：整页纸面是纯白，页面周围的工作区是浅灰 `#E8EAED`，白得发亮。
- PDF：页白更顽固——即使把应用垫在页面下的底色改成米色，页面仍然纯白。

## 问题原因

两条各自独立的路径。

第一，页面与网格的底色都来自 `crates/apex-app/src/theme.rs` 的 `Paper::BG`，它是一个
编译期常量 `Color32::WHITE`，无处可调。

第二，PDF 的页白不是应用画的，而是 pdfium 把每一页渲染成一张位图，位图里已经带了白底。
先改 `set_clear_color` 再叠加，会被位图盖住；实测把清屏色改成米色，页面依旧纯白。

## 解决方案

新增设置项 `warm_paper`（界面名「暖色背景」，默认关闭），并在选项 > 常规里、
「更清晰的文字」下面加一个复选框。

- `Paper::BG` 从常量改为函数 `Paper::BG()`：开启时返回 `#E9E7DE`（柔和米色），关闭时返回纯白。
  之所以必须改成函数，是因为 `const` 在编译期定死，无法跟随运行期开关；调用处只是多了一对括号，名字不变。
- PDF 页纹理在绘制时用 `Paper::BG()` 作为顶点色做乘法着色：白底变成米色纸，黑字仍是黑，彩色图整体轻微变暗。
  这是唯一能盖过位图自带白底的办法，而且零成本（GPU 顶点色，不逐像素处理）。
- pdfium 的清屏色保持纯白：着色已经在绘制时做了一次，清屏若也用米色会叠成两层，页面比其它视图更暗。

没有选择「逐像素把接近白的像素换成纸色」：那需要每页遍历上千万像素（后台线程几十毫秒），
而顶点色着色在观感上等价。

## 修改文件

- `crates/apex-app/src/theme.rs` — `Paper::BG` 由常量改为函数，新增 `warm_paper()` / `set_warm_paper()` 与米色常量。
- `crates/apex-app/src/settings.rs` — 新增 `warm_paper` 字段、默认值、读写。
- `crates/apex-app/src/app/options.rs` — 选项界面加复选框，切换后立即重绘。
- `crates/apex-app/src/app.rs` — 启动时按设置应用。
- `crates/apex-app/src/pdf_view/pages.rs` — 页纹理按纸色着色。
- `crates/apex-app/src/pdf_view.rs` — 页面垫底色改用 `Paper::BG()`。
- 各视图 20 余处 `Paper::BG` 引用 — 改为 `Paper::BG()`，名字不变。
- `crates/apex-app/i18n/en.txt`、`zh.txt` — 新增「暖色背景」文案。

## 验证

- `cargo check -p apex-ohos --target aarch64-unknown-linux-ohos` 通过。
- 构建、打包、覆盖安装成功。
- 设备实测：开启后 Word / Excel / PDF 的纸色都变为米色，关闭后恢复纯白；PDF 必须靠纹理着色才生效，这一点已确认。
