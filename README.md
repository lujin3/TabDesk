# TabDesk

跨平台多标签远程桌面管理器。基于 [Devolutions IronRDP](https://github.com/Devolutions/IronRDP)
的客户端引擎，功能形态类似 `ironrdp-viewer`，但支持多桌面连接管理和标签切换：
可以同时打开多个远程桌面，用顶部标签切换，后台标签保持连接。

## 当前状态（v0.1 脚手架）

已接线：

- 连接管理：新增 / 编辑 / 删除连接（名称、主机、端口、用户名、域、桌面尺寸），
  配置以 JSON 保存在系统配置目录（`TabDesk/profiles.json`）。
  **密码不保存**，每次连接时临时输入。
- 多标签：每个标签一个独立的 IronRDP 会话任务；后台标签保持连接、只保留
  最新一帧，只渲染当前标签；切换/关闭标签时释放所有按键，防止远程端卡键。
- 远程画面：IronRDP 解码后的 framebuffer 上传为 egui 纹理，保持宽高比居中显示。
- 输入捕获：点击画面进入捕获，键盘/鼠标/滚轮在 winit 层截获并转发到远程端
  （含修饰键、方向键、F1–F12、小键盘等常用键的 set-1 scancode 映射）；
  按 Esc 或点击画面外退出捕获，界面上有状态提示。
- Ctrl+Alt+Del 按钮；窗口尺寸变化时防抖 300ms 后通知远程桌面改尺寸。

未做（后续版本）：

- 剪贴板重定向、音频、磁盘/打印机等设备重定向（IronRDP 有对应 feature，未启用）
- 密码存系统钥匙串（Windows 凭据管理器 / macOS Keychain / Linux Secret Service）
- 全屏、多显示器、远程光标形状同步、`.rdp` 文件导入
- 连接分组/搜索、断线自动重连的界面提示

## 架构

```
┌────────────────────────────────────────────────────────┐
│ main.rs   winit 事件循环 + wgpu 渲染                    │
│           捕获时截获原始键盘/鼠标 → 当前会话             │
│           未捕获时事件交给 egui                         │
├────────────────────────────────────────────────────────┤
│ ui.rs     egui 管理界面：连接列表 / 标签栏 / 画面 / 状态 │
│ app.rs    应用状态：连接列表、标签列表、当前标签、表单   │
│ profile.rs 连接配置结构 + JSON 持久化（不含密码）        │
│ keymap.rs winit 物理键位 → RDP set-1 scancode           │
├────────────────────────────────────────────────────────┤
│ session.rs 每标签一个会话（专用线程 + 自有 tokio 运行时， │
│   因为 RdpClient::run() 的 future 不是 Send，与 viewer    │
│   一致）: RdpClient::run() + 输出事件消费任务            │
│   消费 RdpOutputEvent → 共享状态                         │
│                 （状态 / 最新帧 / 桌面尺寸）→ 唤醒重绘   │
│   输入: ironrdp-input Database 组装 FastPath 事件发送    │
└────────────────────────────────────────────────────────┘
```

设计要点：

- **不 fork `ironrdp-viewer`**：依赖 `ironrdp` 的 `client` feature
  （即 `ironrdp-client` 引擎库），viewer 只作为键盘映射、画面格式等
  参考实现。版本锁定 `ironrdp =0.19.0`、egui 家族 `=0.38.1`（配 wgpu 30、
  winit 0.30），升级时需对照上游源码核对 API。
- **不用 Tauri / eframe**：远程画面每帧是整块 framebuffer，走 WebView IPC
  拷贝不划算；自己掌控 winit 事件循环才能在桌面区聚焦时截获原始按键
  （Win 键、组合键等），管理 UI 聚焦时才交给 egui。
- 中文字体：egui 默认字体没有中文字形，启动时尝试加载系统 CJK 字体
  （Windows 微软雅黑 / macOS PingFang / Linux Noto Sans CJK 等）。

## 运行

需要 Rust 1.94+（IronRDP 0.19 的 MSRV）。

```sh
cargo run
```

首次运行连接列表为空：点左上角「＋ 新增」填主机、用户名等保存，
选中后点「连接」（或双击），输入密码即可打开远程桌面标签。
点击画面进入键盘/鼠标捕获，按 Esc 退出。

日志：`RUST_LOG=tabdesk=debug cargo run`。

## 验证状态

- `cargo check` / `cargo test` 通过（单元测试覆盖配置持久化往返、
  键盘映射、标签关闭后的选中逻辑）。
- GUI 实际运行、与真实 RDP 服务器的连接、画面颜色与输入手感
  **尚未在真实环境验证**，需要在 Windows/Linux/macOS 实机上测试后确认。
