# 阶段 18 验收记录

## 自动化覆盖

- **串口 / COM 控制台与多后端兼容**（`src-tauri/src/serial.rs`、`src-tauri/src/session.rs`、`src-tauri/src/workspace.rs`）：
  - 单元测试验证串口参数校验（波特率、数据位、停止位、奇偶校验、流控）、`SerialProfileStore` 原子读写与默认恢复、`SessionBackend::Serial` 写入/忽略 Resize/有界关闭、以及对监控/SFTP 等 SSH 专属操作显式拒绝并返回 `SERIAL-UNSUPPORTED`；
  - 验证工作区布局模型接纳 `SessionBackendKind::Serial` 与 `serialProfileId` 引用并拒绝混杂引用。
- **多窗口管理、系统托盘、Quake 模式与全局热键**（`src-tauri/src/window_manager.rs`、`src-tauri/src/desktop_integration.rs`、`src-tauri/src/settings.rs`）：
  - 单元测试验证 `DetachedWindowRegistry` 8 窗口上限拦截（`DESKTOP-WINDOW-LIMIT`）、标签分离载荷一次性读取及合并清理、`parse_windows_hotkey` 组合键解析与无效快捷键拦截；
  - 验证设置项新增 `language`（`zh-CN` / `en-US`）、`minimizeToTray`、`globalHotkeyEnabled`、`globalHotkey`、`quakeModeEnabled` 及 `toggleZoomPane`/`toggleFullscreen` 快捷键校验与持久化往返。
- **OpenSSH 用户证书与 FIDO2 Agent 扩展**（`src-tauri/src/ssh_client.rs`、`src-tauri/src/assets.rs`）：
  - `russh` 本地回环集成测试验证加载合法 `-cert.pub` OpenSSH 用户证书完成服务端校验与拒绝畸形证书（`AUTH-CERT-INVALID`）；
  - 单元测试验证 Agent 算法分类正确识别常规算法、OpenSSH 证书（`is_certificate`）与 FIDO2/U2F 硬件密钥（`sk-*` / `is_hardware_key`），以及 `certificatePath` 在身份模板与连接配置中的持久化。
- **Docker & Kubernetes 容器快捷发现**（`src-tauri/src/containers.rs`）：
  - 单元测试验证 `docker ps` 与 `kubectl get pods` JSON/NDJSON 解析、安全目标与 Shell 白名单校验（拦截注入字符返回 `CONTAINER-INVALID-TARGET`）及 `exec` 参数构造。
- **前端工作区、国际化与领域模型测试**（`src/lib/i18n.test.ts`、`src/lib/ipc.test.ts`、`src/features/workspace/WorkspaceView.test.ts`、`src/domain/workspace/types.test.ts`、`src/domain/terminal/settings.test.ts`、`src/domain/terminal/shortcuts.test.ts`、`src/domain/serial/types.test.ts`、`src/domain/containers/types.test.ts`、`src/features/sessions/useSessionController.test.ts`）：
  - 全部 18 个前端测试文件、74 个测试通过，验证中英双语切换与错误码本地化（`localizeErrorMessage`）、窗格 Zoom 状态恢复与跨分支拖拽互换、`serial` 会话状态机、新快捷动作校验及串口/容器前端配置约束。

## 本地 CI 与安全检查

- 同步递增应用版本至 `0.1.0-25` 并通过 `npm run release:version`；
- 完整通过 `npm run release:test`（`oxlint`、`vitest`、`tsc -b && vite build`、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`）；
- 通过 `npm run release:audit` 安全扫描与 `git diff --check`，确认无硬编码凭据、无命令注入及无格式异常。
