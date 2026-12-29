# TabDesk

跨平台多标签远程桌面管理器。基于 [Devolutions IronRDP](https://github.com/Devolutions/IronRDP)
的客户端引擎，支持多桌面连接管理和标签切换：
可以同时打开多个远程桌面，用顶部标签切换，后台标签保持连接。

## 功能

- 连接管理：新增 / 编辑 / 删除连接（名称、主机、端口、用户名、域、桌面尺寸），
  配置以 JSON 保存在系统配置目录（`TabDesk/profiles.json`，不含密码）。
  连接时可勾选「记住密码」存入系统钥匙串（Windows 凭据管理器 /
  macOS Keychain / Linux Secret Service），下次直接连接；
  不勾选则每次临时输入。删除连接会同时删除记住的密码，
  也可以在连接列表里单独清除。钥匙串不可用时降级为每次手动输入。
- 多标签：每个标签一个独立的 IronRDP 会话；后台标签保持连接、只保留
  最新一帧，只渲染当前标签；切换/关闭标签时释放所有按键，防止远程端卡键。
- 远程画面：IronRDP 解码后的 framebuffer 上传为 egui 纹理，保持宽高比居中显示。
- 输入捕获：点击画面进入捕获，键盘/鼠标/滚轮在 winit 层截获并转发到远程端
  （含修饰键、方向键、F1–F12、小键盘等常用键的 set-1 scancode 映射）；
  按 Esc 或点击画面外退出捕获，界面上有状态提示。
- 文本剪贴板重定向：本地与远程之间复制粘贴文本双向可用。
  本地剪贴板只和**当前标签**同步——本地复制只宣布给当前标签，
  切标签时把本地文本重新宣布给新标签；后台标签远程复制的文本
  在切到该标签时取回本地。
- 断开 / 重连：标签栏可断开当前桌面（标签保留、显示状态和原因），
  再一键重连（有记住的密码直接连，没有则弹密码框），不新增标签。
- 全屏：标签栏「全屏」按钮，或 Ctrl+Alt+Enter（捕获/未捕获都行，
  不发给远程端），未捕获时也可以按 F11。Esc 分层退出：
  捕获时先退捕获，未捕获且全屏时退全屏。
- Ctrl+Alt+Del 按钮；窗口尺寸变化（含进出全屏）时防抖 300ms
  后通知远程桌面改尺寸，远程分辨率跟随窗口。
- Windows 免安装版：`TabDesk-windows-x64-portable.zip` 解压即用，
  单个 exe 静态链接 C 运行时，不依赖 VC++ 运行库；包内带
  `portable.txt` 标记，连接配置存在 exe 同目录的 `profiles.json`，
  整个文件夹拷到 U 盘或另一台电脑即可用（记住的密码仍在系统
  凭据管理器里，不随文件夹走）。删掉 `portable.txt` 则改用
  系统配置目录。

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
│ secret.rs 记住密码：系统钥匙串存取（可降级）            │
│ clipboard.rs 文本剪贴板重定向：多标签共享，只同步当前标签│
│ keymap.rs winit 物理键位 → RDP set-1 scancode           │
├────────────────────────────────────────────────────────┤
│ session.rs 每标签一个会话（专用线程 + 自有 tokio 运行时， │
│   因为 RdpClient::run() 的 future 不是 Send）:           │
│   RdpClient::run() + 输出事件消费任务                    │
│   消费 RdpOutputEvent → 共享状态                         │
│                 （状态 / 最新帧 / 桌面尺寸）→ 唤醒重绘   │
│   输入: ironrdp-input Database 组装 FastPath 事件发送    │
└────────────────────────────────────────────────────────┘
```

设计要点：

- 依赖 `ironrdp` 的 `client` feature（即 `ironrdp-client` 引擎库）。
  版本锁定 `ironrdp =0.19.0`、egui 家族 `=0.38.1`（配 wgpu 30、
  winit 0.30），升级时需对照上游源码核对 API。
- **不用 Tauri / eframe**：远程画面每帧是整块 framebuffer，走 WebView IPC
  拷贝不划算；自己掌控 winit 事件循环才能在桌面区聚焦时截获原始按键
  （Win 键、组合键等），管理 UI 聚焦时才交给 egui。
- 中文字体：egui 默认字体没有中文字形，启动时尝试加载系统 CJK 字体
  （Windows 微软雅黑 / macOS PingFang / Linux Noto Sans CJK 等）。

## 下载

| 平台 | 文件 |
| --- | --- |
| Windows x64 · 安装版 | `TabDesk-<版本>-windows-x64.msi` |
| Windows x64 · 免安装版 | `TabDesk-<版本>-windows-x64.exe` |
| Debian / Ubuntu x64 | `TabDesk-<版本>-linux-x64.deb` |

免安装版配置保存在系统配置目录；exe 旁放一个 `portable.txt`
则配置保存在 exe 同目录。记住的密码存在系统钥匙串，不随目录走。

## 运行

需要 Rust 1.94+（IronRDP 0.19 的 MSRV）。

```sh
cargo run
```

首次运行连接列表为空：点顶部「＋」打开连接页，点「新增连接」
填主机、用户名等保存；点卡片即可打开远程桌面标签，勾选
「记住密码」后下次直接打开。顶部 tab 切换多个桌面，tab 上的
× 断开。点击画面进入键盘/鼠标捕获，按 Esc 退出捕获；
Ctrl+Alt+Enter 切换全屏，Ctrl+Alt+End 给远程端发 Ctrl+Alt+Del。

日志：`RUST_LOG=tabdesk=debug cargo run`。
