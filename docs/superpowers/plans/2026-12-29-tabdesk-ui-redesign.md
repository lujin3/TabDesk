# TabDesk 清爽原生工作台 UI 改版实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在不改变 TabDesk 远程桌面核心行为的前提下，完成清爽、紧凑、易用的顶部标签栏、连接卡片、远程画面状态反馈和弹窗视觉改版。

**Architecture:** 主要在 `src/ui.rs` 内完成颜色令牌、egui 布局、卡片和状态反馈重构；`src/app.rs` 增加捕获提示所需的时间状态，`src/main.rs` 只在进入/退出捕获时维护该状态并确保短暂提示期间重绘。保留现有 `App`、`Session` 和 winit 事件分工，不新增依赖。

**Tech Stack:** Rust 1.94、egui/egui-winit/egui-wgpu 0.38.1、winit 0.30.13、现有 IronRDP 会话层。

**Spec:** `docs/superpowers/specs/2026-12-29-tabdesk-ui-design.md`

## Global Constraints

- 不修改 Ubuntu 远程系统的主题、壁纸、系统面板或远程桌面内容。
- 不引入左侧连接栏或常驻远程控制浮层。
- 不改变 RDP 会话、输入转发、剪贴板、密码存储、标签切换和全屏逻辑。
- 不新增 crate；继续使用 egui 0.38.1 现有 API。
- 顶栏目标视觉高度约 38px；标签约 28px；品牌标识约 24px；新增按钮约 28px。
- 颜色不作为唯一状态载体；连接状态必须有文字或可读 tooltip。
- 长连接名称、主机地址和账号必须在可用空间内截断，不得与操作区覆盖。
- 连接中使用轻量 `egui::Spinner`；捕获提示显示 2–3 秒后淡出。
- 允许对 `src/app.rs` 和 `src/main.rs` 做捕获提示所需的小范围配合修改，但不改 RDP 事件转发逻辑。

## Review Focus

- 长中文连接名称 + 编辑/删除操作：卡片标题必须截断且操作区始终可点击。测试：运行 UI 并创建长名称配置，检查无覆盖。
- 长主机/账号 + 已打开徽章：地址和元信息必须在独立可用宽度内截断。测试：使用长 host、域名和用户名检查卡片。
- 顶栏拖动/双击与标签、关闭、加号、窗口控制按钮：只有空白区触发窗口动作。测试：逐一点击控件并在空白区拖动/双击。
- 连接中无远程帧：显示文案与 spinner，不把连接中误判为断开。测试：连接尚未建立时观察中央状态。
- 捕获提示的定时淡出：进入画面后提示出现、约 2–3 秒后消失，Esc 仍退出捕获。测试：静止远程画面下计时观察。

---

### Task 1: UI 令牌与主题层级

**Files:**
- Modify: `src/ui.rs:21-172`
- Test: 手动检查 + `cargo check`

**Interfaces:**
- Consumes: 现有 `show`、`apply_theme`、egui 0.38.1 `Visuals` 和 `Style`。
- Produces: 统一颜色常量（`BG`、`PANEL`/`SURFACE`、`CARD`、`CARD_HOVER`、`BORDER`、`PRIMARY`、`ACCENT_SOFT`、`TEXT`、`MUTED`、`FAINT`、`GREEN`/`SUCCESS`、`WARNING`、`RED`/`DANGER`、`DESKTOP_BG`）和统一字号层级供后续任务使用。

- [ ] **Step 1: 替换颜色令牌**

将 `src/ui.rs` 顶部颜色常量调整到设计文档的语义值：页面背景 `#F4F6F8`、表面 `#FFFFFF`、次级表面 `#F7F9FC`、主色 `#3974E8`、浅强调 `#EAF1FF`、文字 `#172033`、辅助文字 `#667085`、边界 `#E3E8F0`、远程承托层 `#171B22`、成功 `#219653`、警告 `#C98918`、危险 `#C83B47`。保留已有调用名或建立最小别名，避免无关逻辑变更。

- [ ] **Step 2: 更新 `apply_theme(ctx: &egui::Context)`**

将 panel/window/widget 的 fill、stroke、hover、active、selection、error/warn 颜色全部改为上述语义令牌；字号设置为顶栏/标签 13px、正文 14px、按钮 13.5–14px、标题 23px、小字 11.5–12.5px。圆角和间距只做紧凑化，不为所有控件增加装饰性阴影。

- [ ] **Step 3: 运行编译检查**

Run: `cargo check`
Expected: PASS，且没有新增编译错误。

### Task 2: 紧凑顶栏与窗口控制

**Files:**
- Modify: `src/ui.rs:47-83, 178-403`
- Test: 手动交互验收 + `cargo check`

**Interfaces:**
- Consumes: Task 1 的颜色令牌；现有 `App::tabs`、`App::show_home`、`WindowAction`、`control_rects` 排除逻辑。
- Produces: 紧凑 `tab_bar`、稳定窗口控制绘制，保留 `switch_tab`/`close_tab`/拖动/双击行为。

- [ ] **Step 1: 收紧顶栏容器**

将普通顶栏和全屏唤出顶栏的上下内边距调整到约 4px；将全屏唤出阈值同步到新的顶栏高度；将 `tab_bar` 的拖动矩形从固定 32px 改为与目标标签行高一致的常量（约 28px），保证拖动矩形不覆盖中央区。

- [ ] **Step 2: 重排 `tab_bar` 的标签尺寸与层级**

品牌标识使用约 24×24；标签视觉高度约 28px、标签文字 13px、标签宽度设置上限并使用 `Label::truncate()` 或等价的 painter 截断，避免长标题撑开整个顶栏。当前标签使用 `ACCENT_SOFT` 和细边框，非当前标签使用透明/次级表面。状态点使用 success/warning/faint/danger 语义颜色并保留 tooltip。关闭按钮弱化但保留独立点击区域；新增连接按钮约 28px，采用轻量强调。

- [ ] **Step 3: 重写 `window_button` 的绘制**

保持按钮可点击矩形不小于约 28×28，在 painter 中绘制最小化横线、最大化方框、还原双方框、关闭叉线；取消依赖 `—`、`□`、`❐`、`×` 字符的视觉一致性。关闭按钮 hover 使用危险色背景，其余按钮 hover 使用浅次级表面。

- [ ] **Step 4: 运行编译检查**

Run: `cargo check`
Expected: PASS。

- [ ] **Step 5: 手动验证顶栏行为**

Run: `cargo run`
Expected: 标签切换、关闭、加号、窗口最小化/最大化/关闭、空白处拖动、空白处双击最大化、全屏顶部唤出均可用；控件点击不触发拖动或双击。

### Task 3: 连接首页与卡片布局

**Files:**
- Modify: `src/ui.rs:405-711`
- Test: 手动长文本验收 + `cargo check`

**Interfaces:**
- Consumes: Task 1 的颜色令牌；Task 2 的紧凑风格；现有 `CardAction`、`card_grid`、`App` profile 操作。
- Produces: 三段式 `profile_card`、统一 `new_card`，保留点击打开/切换、编辑、删除和新增动作。

- [ ] **Step 1: 保留并明确首页网格尺寸常量**

在 `card_grid` 中集中定义普通卡片和新增卡片的尺寸、间距；继续使用响应式列数和滚动区域。首页标题与连接数量采用新的字号/颜色层级，不改变数据和动作语义。

- [ ] **Step 2: 重写 `profile_card` 的布局**

删除依赖 `64/41/72/98/94` 等绝对偏移的标题、地址和元信息绘制。使用固定卡片 frame + 内部布局区域：标题区预留独立操作区；地址区使用可用宽度截断；底部元信息区为账号和“已打开/已记住密码”状态分别预留空间。编辑/删除使用真实 egui 交互控件或明确的 `ui.interact` 区域，并确保它们的响应注册在整卡片响应之后。

- [ ] **Step 3: 统一 `new_card` 的视觉**

让新增卡片与普通卡片共享圆角、边界、尺寸和 hover 背景；保留虚线边框和“新增连接”文案，但降低装饰对比度，使它成为同网格中的同等级入口。

- [ ] **Step 4: 处理消息提示**

将首页 `secret_unavailable` 和 `message` 从裸红字改为浅危险背景、边框和可读文字的提示条；不改变消息来源和清除时机。

- [ ] **Step 5: 运行检查并手动验证**

Run: `cargo check`
Expected: PASS。

Run: `cargo run`
Expected: 创建/编辑长中文名称、长主机、域名和用户名后，卡片不重叠；整卡片点击打开，编辑/删除点击不会触发打开；新增卡片和已打开状态清晰可识别。

### Task 4: 远程桌面连接状态与捕获提示

**Files:**
- Modify: `src/app.rs:115-216, 428-443`
- Modify: `src/main.rs:202-210, 681-695, 706-747`
- Modify: `src/ui.rs:713-846`
- Test: 状态手动验收 + `cargo check`

**Interfaces:**
- Consumes: `App::captured`、`SessionStatus`、现有 `wake` 与纹理更新逻辑。
- Produces: `App::captured_at: Option<Instant>`；用于开始/结束捕获的状态方法（建议 `begin_capture()` / `end_capture()`，签名由实现者按现有借用关系落地）；desktop 状态渲染和短暂提示。

- [ ] **Step 1: 增加捕获时间状态**

在 `App` 增加 `captured_at: Option<std::time::Instant>`，初始化为 `None`。为进入捕获和退出捕获提供集中方法，进入时设置 `captured=true` 与当前时间，退出时设置 `captured=false`、清除时间并继续执行现有 `release_all()`；将现有设置 `captured` 的路径改为使用这些方法，避免遗漏时间状态。

- [ ] **Step 2: 更新捕获事件路径**

在 `main.rs` 中，点击远程画面进入捕获时调用新的开始方法；`exit_capture` 调用结束方法。保持所有键盘、鼠标、滚轮转发顺序不变。捕获开始后请求一次重绘；在 `about_to_wait` 中，如果捕获提示仍在 2–3 秒窗口内，设置下一次唤醒时间不晚于提示结束时间，以便静止远程画面时提示仍能按时消失。

- [ ] **Step 3: 更新 `desktop` 承托和连接中状态**

将画面外部填充为 `DESKTOP_BG`。在无 frame 时按 session 状态分支：Connecting 显示 `egui::Spinner` + “正在连接…”；其他非终态显示对应状态文字；避免把 Connecting 当作断开。Spinner 只做轻量反馈，不引入新依赖。

- [ ] **Step 4: 更新断开遮罩**

继续保留最后一帧，使用深色半透明遮罩，在稳定的 anchored `egui::Area` 中展示状态原因和“重连”按钮；按钮保持现有 `app.request_reconnect(idx, wake)` 行为。使用稳定 id，避免每帧 `Id::unique` 导致 hover/focus 状态丢失。

- [ ] **Step 5: 添加捕获提示**

当 `captured` 且 `captured_at` 距今小于约 2.5 秒时，在画面底部居中显示浅色半透明提示条：`正在控制远程桌面 · 按 Esc 退出`。提示不放在顶部，避免与 Ubuntu 顶栏和全屏唤出交互冲突；在结束时间后不再绘制。

- [ ] **Step 6: 运行检查并手动验证**

Run: `cargo check`
Expected: PASS。

Run: `cargo run`
Expected: 连接中有 spinner 与文字；断开保留最后一帧并有重连入口；进入捕获提示出现并在静止画面约 2.5 秒后消失；Esc 仍退出捕获。

### Task 5: 表单、密码窗口与错误反馈

**Files:**
- Modify: `src/ui.rs:848-1056`
- Test: 手动表单验收 + `cargo check`

**Interfaces:**
- Consumes: Task 1 的主题令牌；现有 `ProfileForm`、`PasswordPrompt`、`App::message` 和钥匙串状态。
- Produces: 统一 `field`、窗口布局、按钮和错误提示，不改变保存/取消/连接/记住密码语义。

- [ ] **Step 1: 统一字段组件**

更新 `field` 使字段标签使用 12.5px 辅助色、输入框具有一致高度和边距；用户名/端口列布局使用明确可伸缩比例，不依赖 200/120 的脆弱分配。

- [ ] **Step 2: 统一新增/编辑窗口**

保持约 340px 的窗口宽度和居中定位；把“桌面尺寸自动跟随窗口，不用填”降级为辅助说明；统一标题、字段间距、清除密码的危险样式、错误提示和底部取消/保存按钮。

- [ ] **Step 3: 统一密码窗口**

沿用连接/重连标题和主机账号说明；统一密码字段、记住密码复选框和按钮尺寸；使 Enter 提交行为保持现状。

- [ ] **Step 4: 运行检查并手动验证**

Run: `cargo check`
Expected: PASS。

Run: `cargo run`
Expected: 新增、编辑、保存、取消、密码连接、重连、记住密码和错误提示均保持原有语义，视觉层级统一。

### Task 6: 全量验证与收尾

**Files:**
- Modify: `src/ui.rs`, `src/app.rs`, `src/main.rs`（仅必要修正）
- Test: 全量工程检查 + 视觉回归

- [ ] **Step 1: 格式化检查**

Run: `cargo fmt --check`
Expected: PASS；若失败，运行 `cargo fmt` 后重新检查。

- [ ] **Step 2: 运行单元测试**

Run: `cargo test`
Expected: 现有测试全部通过，无回归。

- [ ] **Step 3: 运行编译检查**

Run: `cargo check`
Expected: PASS，无错误。

- [ ] **Step 4: 运行应用做人工验收**

Run: `cargo run`
Expected：重点检查顶栏约 38px、Ubuntu 远程画面边界、长文本卡片、连接中 spinner、断开重连、捕获提示淡出、全屏唤出、Esc 分层退出和窗口拖动/双击最大化。

- [ ] **Step 5: 检查差异范围**

Run: `git diff --stat && git status --short`
Expected：只包含设计文档、计划文档和 UI/捕获提示所需源码，不包含依赖锁文件的无关变化或生成的敏感文件。
