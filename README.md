# TabDesk

<img src="assets/icon.svg" width="96" alt="TabDesk 图标">

跨平台多标签远程桌面管理器。基于 [Devolutions IronRDP](https://github.com/Devolutions/IronRDP)
的客户端引擎，支持多桌面连接管理和标签切换：
可以同时打开多个远程桌面，用顶部标签切换，后台标签保持连接。

## 功能

- 连接管理：新增 / 编辑 / 删除连接（名称、主机、端口、用户名、域、显示设置），
  配置以 JSON 保存在系统配置目录（`TabDesk/profiles.json`，不含密码）。
  连接时可勾选「记住密码」存入系统钥匙串（Windows 凭据管理器 /
  macOS Keychain / Linux Secret Service），下次直接连接；
  不勾选则每次临时输入。删除连接会同时删除记住的密码，
  也可以在连接列表里单独清除。钥匙串不可用时降级为每次手动输入。
- 多标签：每个标签一个独立的 IronRDP 会话；后台标签保持连接、只保留
  最新一帧，只渲染当前标签；切换/关闭标签时释放所有按键，防止远程端卡键。
- 远程画面：IronRDP 解码后的 framebuffer 显示在 Slint 界面里。
  每个连接可设显示模式：适应窗口大小（默认，远程分辨率跟随窗口）、
  自定义分辨率或本机屏幕分辨率（拉伸填满或固定等比居中），
  以及 100%–200% 显示缩放，画面太小时调大即可。
- 输入捕获：点击画面进入捕获，键盘/鼠标/滚轮转发到远程端
  （含左右修饰键、方向键、F1–F12 等常用键的 set-1 scancode 映射）；
  按 Esc 或点击画面外退出捕获。
- 剪贴板重定向：本地与远程之间复制粘贴文本和文件双向可用
  （IronRDP 原生后端）。多标签时每个会话各自监听系统剪贴板，
  本地复制会同步到所有打开的标签。
- 声音重定向开启；打印机、串并口、智能卡等设备重定向开启，
  本地驱动器默认不共享。
- 断开 / 重连：标签上的 × 断开并关闭标签；连接中断时标签保留、
  显示状态和原因，可一键重连（有记住的密码直接连，没有则弹
  密码框），不新增标签。
- 全屏：Ctrl+Alt+Enter（捕获/未捕获都行，不发给远程端），
  未捕获时也可以按 F11；全屏时顶栏隐藏，鼠标移到顶部边缘浮现。
  Esc 分层退出：捕获时先退捕获，未捕获且全屏时退全屏。
- 捕获时 Ctrl+Alt+End 给远程端发 Ctrl+Alt+Del；
  「适应窗口大小」模式下窗口尺寸变化（含进出全屏）时防抖 300ms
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
│ ui/app.slint Slint 界面：顶栏标签 / 连接卡片 / 画面 /   │
│           弹窗（build.rs 编译）                         │
│ main.rs   窗口与界面胶水：状态同步、捕获输入转发、        │
│           resize 防抖                                   │
├────────────────────────────────────────────────────────┤
│ app.rs    应用状态：连接列表、标签列表、当前标签、表单   │
│ profile.rs 连接配置结构 + JSON 持久化（不含密码）        │
│ secret.rs 记住密码：系统钥匙串存取（可降级）            │
│ keymap.rs Slint 键事件 → RDP set-1 scancode             │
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

- 依赖 `ironrdp` 的 `client` feature（即 `ironrdp-client` 引擎库），
  版本锁定 `ironrdp =0.19.0`，升级时需对照上游源码核对 API。
- 界面用 Slint 声明式 UI（`ui/app.slint`），远程画面每帧整块
  framebuffer 转成 Slint Image 显示；顶栏即标题栏（Windows/Linux
  无系统装饰，拖拽/边缘缩放走 winit 后端，macOS 用原生装饰）。
- 键盘按 Slint 键事件的逻辑键映射 scancode（字母按字符，
  QWERTY 布局假设；小键盘与主键盘区同名键不区分）。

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
