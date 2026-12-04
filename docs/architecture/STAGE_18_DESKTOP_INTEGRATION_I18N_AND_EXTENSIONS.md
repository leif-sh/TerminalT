# 阶段 18 架构：桌面端高级窗口管理、国际化与扩展协议

## 多窗口生命周期与桌面集成（`window_manager.rs` / `desktop_integration.rs`）

- **单进程多窗口会话所有权不变式**：
  - 主窗口与最多 8 个 `detached-*` 独立窗口（超限返回 `DESKTOP-WINDOW-LIMIT`）共享同一个 Rust 进程内的 `SessionRegistry` 与会话 I/O 事件总线。
  - `detach_workspace_tab` 在后端生成只读一次的 `DetachedTabPayload` 并创建带有 `?window=<label>` 查询参数的新 `WebviewWindow`；新窗口初始化时调用 `take_detached_tab_payload` 一次性消费该载荷并接管既有 `sessionId`，避免重复握手；`merge_detached_tab` 则通过事件将标签状态回传主窗口并释放分离子窗口实例。
  - 所有新建标签默认通过 `is_detached_window` 隔离工作区自动持久化写回，防止分离窗口关闭时覆盖主窗口完整工作区布局。
- **系统托盘、Quake 下拉模式与 Win32 全局热键**：
  - `AppExitState` 统一区分“点击关闭隐藏到托盘（`minimizeToTray`）”与“托盘退出 / 更新安装重启（`mark_exiting`）”，避免主窗口被 `CloseRequested` 拦截导致无法退出进程。
  - `GlobalHotkeyManager` 在专用 STA/消息线程内调用 Win32 `RegisterHotKey` 并监听 `WM_HOTKEY`；配置变更或 `shutdown_runtime` 时通过 `PostThreadMessageW(WM_QUIT)` 有界同步退 thread 并执行 `UnregisterHotKey`，杜绝热键残留。
  - Quake 下拉模式通过 `WebviewWindow` 获取当前监视器物理工作区尺寸，在显示时自动贴顶居中展开（可恢复先前的非全屏窗体状态）。

## 双语国际化架构（`src/lib/i18n.ts` / `settings.rs`）

- 前端使用轻量响应式订阅 store（`useI18n` / `setLocale` / `t` / `tf`），与 `TerminalSettings.language` 双向同步，并在每次语言切换后通过 `rebuild_tray_menu_command` 实时同步系统托盘菜单文本。
- `normalizeCommandError` 集成 `localizeErrorMessage`，按稳定后端错误码前缀/精确码提供双语错误说明，同时保留原始诊断详情与错误码。

## 串口、OpenSSH 证书/FIDO2 与容器快捷终端（`serial.rs` / `ssh_client.rs` / `containers.rs`）

- **串口传输后端（`SessionBackend::Serial`）**：
  - 使用 `windows-sys` 调用 Win32 `CreateFileW` / `SetCommState` / `SetCommTimeouts` 及 RAII `OwnedSerialHandle` 管理串口句柄，并在专用阻塞读线程中向前端推送原始字节与写入 `SessionLogRegistry`。
  - 在 `session.rs` 中将 `SessionBackendKind::Serial` 与 `LocalPty` 一样纳入受约束协议矩阵，禁止直接复用 SSH `exec` / SFTP / 隧道通道，所有不适用的 SSH 动作统一返回 `SERIAL-UNSUPPORTED`；应用退出时 `close_all_bounded` 显式触发读线程退出并关闭设备句柄。
- **OpenSSH 用户证书与 FIDO2 Agent**：
  - `ssh_client.rs` 使用 `russh::keys::Certificate::from_openssh` 解析证书并通过 `authenticate_openssh_cert` 提交给服务端（支持从文件读取并通过 `russh::keys::load_secret_key` 加载关联私钥），格式错误统一返回 `AUTH-CERT-INVALID`；在 `list_agent_identities` 与 Agent 签名路径标注 `is_certificate` 和 `is_hardware_key`（`sk-*`），向前端发出硬件触控等待进度提示。
- **Docker / Kubernetes ConPTY 包装器（`containers.rs`）**：
  - 通过 `std::process::Command`（`CREATE_NO_WINDOW`）调用 `docker ps` 与 `kubectl get pods` 收集运行态目标；在调用 `local_pty::spawn_local_pty_session` 前对运行时、容器/Pod ID、命名空间与 Shell 执行白名单字符校验（`CONTAINER-INVALID-TARGET`），确保零 Shell 拼接注入风险。
