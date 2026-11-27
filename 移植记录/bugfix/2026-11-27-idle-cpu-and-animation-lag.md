# 首页空闲 CPU 3%，降帧率后动效延迟

## 问题描述

两个连着的问题：首页什么都不做时 CPU 占用偏高；为了省 CPU 把空闲帧率降下来之后，停一会儿再操作，界面要慢一拍才有反应。

## 问题表现

- 打开应用停在首页，不动鼠标：单核约 3% 占用，且一直持续。
- 日志里每帧都有 `[apex-ohos]` 帧率信息，说明帧在不停地产出。
- 降帧率到 1 fps 后 CPU 下来了，但「鼠标停两秒再移动」「点一下按钮」的第一次反应要等一次 vsync，肉眼可见地钝。
- 一直连续操作时反而没有延迟。

## 问题原因

### CPU：延迟重绘被当成立即重绘

原实现按「egui 有没有请求重绘」决定要不要画：

```rust
Event::WindowRedraw(_) => {
    if self.repaint || self.ctx.has_requested_repaint() { self.run_frame(); }
}
```

`Context::has_requested_repaint()` 的语义是「有 outstanding 请求 **或** repaint_delay 不是 MAX」：

```rust
0 < self.repaint_causes.outstanding() || self.repaint_delay < Duration::MAX
```

应用里有个自停止的「心跳」在每帧请求一次延迟重绘（自动保存、光标闪烁、tooltip 计时都用这个）。于是 `has_requested_repaint()` 永远为 true，vsync 每来一次就画一帧，即使画面没有任何变化。桌面 eframe 不看这个函数，而是用 `repaint_delay` 排 `WaitUntil`（`eframe-0.36.2/src/native/run.rs`），鸿蒙实现漏了这一步。

### 第一次动手就钝：空闲帧率太低

把调度改成按 `repaint_delay` 之后，空闲时确实不画了。但为了「空闲成本最低」，把空闲帧率设成了 1 fps。帧率低意味着**下一次 vsync 回调在 1 秒之后**，输入事件到来时虽然 `repaint = true`，却要等回调才画。

连续操作时感觉不到，是因为每次操作后应用自己会请求下一帧，帧率被临时拉高，形成了惯性；停一会儿之后惯性断了，就回到 1 fps 的慢节奏。

## 解决方案

### 1. 按 `repaint_delay` 调度，而不是 `has_requested_repaint`

```rust
let delay = output.viewport_output
    .get(&egui::ViewportId::ROOT)
    .map_or(Duration::MAX, |viewport| viewport.repaint_delay);
if delay.is_zero() {
    self.repaint = true;                     // 下一帧立刻画
    self.repaint_at = None;
} else if delay == Duration::MAX {
    self.repaint = false;                    // 没事可做
    self.repaint_at = None;
} else {
    self.repaint = false;
    self.repaint_at = Some(Instant::now() + delay);  // 到点再画
}
```

`WindowRedraw` 里只有三种情况会画：`self.repaint`、到期、或者别的线程明确请求了立即重绘。

### 2. 跨线程的重绘请求单独承接

`set_request_repaint_callback` 对**延迟**请求也会回调，直接把它当「立即重绘」会让心跳又把帧率拉满。用 `info.delay.is_zero()` 区分：

- 零延迟 → `Arc<AtomicBool>` 置位，下一帧画。
- 有延迟 → 记进 `Arc<Mutex<Option<Instant>>>`，只保留最早的那个到期时刻。

### 3. 空闲时降帧率，但不要降得太狠

```rust
const IDLE_FRAME_RATE_AFTER: Duration = Duration::from_secs(2);
const MIN_FRAME_INTERVAL: Duration = Duration::from_millis(8);

let idle = delay == Duration::MAX || delay > IDLE_FRAME_RATE_AFTER;
if idle != self.idle_frame_rate {
    self.idle_frame_rate = idle;
    if idle { self.native.set_frame_rate(20, 20, 20); }
    else    { self.native.set_frame_rate(30, 120, 60); }
}
```

两个数字的来由：

- **阈值 2 秒**：光标闪烁周期约 530 ms，若阈值小于它，光标每闪一次就会「离开空闲 → 回到 60 fps → 再进空闲」，帧率在两种状态间反复切换，比不降还费。2 秒稳稳盖住一个闪烁周期。
- **空闲 20 fps**：1 fps 时首次操作的等待最坏 1 秒；20 fps 最坏 50 ms，一两个帧时间之内，看不出延迟，同时相对 60 fps 仍省下三分之二的回调。

### 4. 输入事件立即画一帧

空闲窗口的下一次回调可能在 50 ms 之后，光靠「下一次 vsync」还是会慢半拍。输入到达时就画：

```rust
Event::Input(input) => {
    input::handle(...);
    if !self.events.is_empty() {
        self.wake_frames();   // 立即恢复 60 fps
        self.draw_if_due();   // 8 ms 节流内直接画一帧
    }
}
```

`MIN_FRAME_INTERVAL` 防的是鼠标回报率高于刷新率：125 Hz 的鼠标两帧间隔 8 ms，不节流会画得比屏幕还快，纯浪费。

### 5. 渲染器就绪的公共步骤抽成 `session_ready`

帧回调、IME 会话、第一帧这三步原先只写在 glow 分支里，wgpu 分支需要同一套，抽成函数供两条路径调用（同时把 `destroy_surface` 里的 `self.wgpu = None` 补上）。

## 修改文件

- `vendor/eframe/src/ohos/mod.rs`：`repaint_delay` 调度、跨线程重绘承接、空闲帧率切换、`draw_if_due`、`wake_frames`、`session_ready`、`last_frame` 记录。

## 验证

- `./packaging/ohos/build.sh`：通过。
- 首页静置 40 秒，日志只出现 `4 frame(s) in 39.3s`（诊断日志，已删除），单核从 3% 降到约 2%，整机占比约 0.25%。
- 鼠标停两秒再移动、停两秒再点按钮：第一次反应即时，无「慢一拍」。
- 光标持续闪烁、连续拖动窗口、滚动长文档：不再在两个帧率之间反复切换。

## 已知限制

- 帧率切换靠 `set_frame_rate`，系统是否严格按 20/60 回调取决于合成器；设备实测有效，不同产品可能有差异。
- 空闲 20 fps 期间，纯由应用自己发起、延迟在 2 秒以内的重绘（tooltip 淡出等）仍按 20 fps 呈现，只有当输入把它唤醒后才回到 60 fps。
