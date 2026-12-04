# 阶段 18 开发文档：桌面端高级窗口管理、国际化与扩展协议

## 阶段目标

在阶段 13～17 的终端工作区、本地 ConPTY、SSH 进阶协议、SFTP 深度工作流及运维增强基础上，完成窗口与桌面端深度集成、完整双语国际化（`zh-CN` / `en-US`）以及串口/COM、OpenSSH 证书与 FIDO2 Agent、Docker/Kubernetes 容器快捷交互等扩展接入能力。

## 主要功能范围

### 1. 高级窗口与桌面端集成

- **单窗格临时最大化（Zoom Pane）与拖拽互换窗格**：
  - 支持在分屏状态下按快捷键（默认 `Ctrl+Shift+Z`）或点击窗格标题栏缩放按钮临时最大化当前活动窗格，再次触发无损恢复原分屏树与各窗格滚动位置。
  - 支持在同标签多窗格间通过标题栏拖拽互换两个窗格绑定的会话，仅更新节点位置而不中断底层 PTY/SSH 会话流。
- **多窗口管理（标签分离 / 合并回主窗口）**：
  - 支持通过 `detach_workspace_tab`（最多同时维护 8 个独立分离窗口，超限返回 `DESKTOP-WINDOW-LIMIT`）将工作区标签分离到 `detached-*` 独立原生 Tauri 窗口继续使用，并支持通过 `merge_detached_tab` 无损迁移回主窗口（底层会话 ID 保持连续不断开）。
  - 主窗口退出或执行应用退出前，通过 `close_all_detached_windows` 显式回收全部子窗口句柄。
- **系统托盘、全局热键、Quake 下拉模式与全屏专注模式**：
  - `desktop_integration.rs` 建立原生系统托盘菜单，展示当前语言的双语菜单项及最多 8 个最近/常用连接快捷入口；支持 `minimizeToTray` 关闭按钮隐藏到托盘。
  - 支持 Win32 `RegisterHotKey` 全局热键（默认 `Ctrl+Alt+T`）呼出/隐藏主窗口，启用 Quake 模式时窗口停靠于主屏上方并支持再次呼出即刻收回；应用关闭或修改热键时通过 `WM_QUIT` 有界唤醒并注销热键线程。
  - 支持 `F11` 及可配置快捷键（默认 `Ctrl+Alt+F`）进入/退出全屏专注模式，隐藏侧栏与主导航专注终端操作。

### 2. 完整双语国际化（`zh-CN` / `en-US`）

- 设置新增 `language`（`'zh-CN' | 'en-US'`），支持在设置中一键即时切换并自动重建系统托盘双语菜单。
- `src/lib/i18n.ts` 建立统一响应式字典与错误码映射表（`localizeErrorMessage`），覆盖连接中心、工作区工具栏、命令面板、快捷键元数据、串口/容器/凭据弹窗及后端错误码提示，无已知静态词条缺失或半中半英混排。

### 3. 扩展协议与认证接入

- **串口 / COM 终端接入（`serial.rs` / `SessionBackendKind::Serial`）**：
  - 通过 Windows 注册表（`HKLM\HARDWARE\DEVICEMAP\SERIALCOMM`）枚举可用 COM 端口，并在前端 `SerialConnectModal` 中配置波特率、数据位、停止位、奇偶校验与流控及保存常用串口配置（`serial-profiles.json`）。
  - 使用 Win32 `CreateFileW`、`DCB`、`COMMTIMEOUTS` 与独立读写泵实现低延迟串口控制台；硬件热拔出时发送 `SERIAL-DISCONNECTED` 提示，对监控/SFTP 等 SSH 专属能力显式返回 `SERIAL-UNSUPPORTED`。
- **SSH OpenSSH 用户证书与 FIDO2/U2F Agent 支持**：
  - 连接模型与共享凭据模板新增可选 `certificatePath`（`-cert.pub` OpenSSH 用户证书），支持标准私钥或证书+私钥组合登录；畸形证书返回 `AUTH-CERT-INVALID`。
  - Windows OpenSSH Agent 身份识别 `sk-*`（`ecdsa-sk` / `ed25519-sk`）硬件密钥及 `-cert.pub` Agent 证书并在凭据面板标识，签名期间向用户提示触摸硬件安全密钥。
- **Docker & Kubernetes 容器快捷发现与交互**：
  - `containers.rs` 以非阻塞子进程（`CREATE_NO_WINDOW`）异步探测本机可用的 `docker ps` 与 `kubectl get pods` 容器清单，严格校验容器目标与 Shell 入口（禁止参数注入，`CONTAINER-INVALID-TARGET`），通过独立 ConPTY 会话直接打开交互 Shell。

## 退出条件

- `npm run release:version`、`npm run release:test`、`npm run release:audit` 与 `git diff --check` 全部通过。
