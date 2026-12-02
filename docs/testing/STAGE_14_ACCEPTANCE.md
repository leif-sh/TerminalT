# 阶段 14 验收记录

## 自动化覆盖

- **多后端注册表与边界隔离**（`src-tauri/src/session.rs`）：验证 `LocalPty` 会话注册、数据写入、尺寸调整、单个关闭与 `close_all_bounded`；验证对本地会话调用 SFTP 目录列表、服务器监控、文件传输、取消传输及隧道启动均返回 `LOCAL-PTY-UNSUPPORTED`。
- **ConPTY、Shell 探测与本地配置存储**（`src-tauri/src/local_pty.rs`）：
  - `parse_wsl_list_output`（UTF-16LE 与 UTF-8）、`build_windows_command_line` 引号转义、`build_unicode_env_block` 变量覆盖；
  - `LocalProfileStore` 参数校验、`LOCAL-PTY-INVALID-CONFIG` / `LOCAL-PTY-SHELL-NOT-FOUND` / `LOCAL-PTY-PROFILE-NOT-FOUND` / `LOCAL-PTY-STORAGE-FAILED` 错误码触发与未来版本只读保护；
  - Windows ConPTY 实测：`detect_local_shells_finds_cmd_and_powershell`、`conpty_cmd_echo_and_exit_code`、`conpty_utf8_resize_and_ctrl_c_interrupt`（UTF-8 中文输出 + Resize + `0x03` 中断恢复）、`conpty_50_consecutive_open_close_cycles_release_all_resources`（50 次连续启停）、`conpty_concurrent_sessions_isolate_io`（双会话输入输出隔离）。
- **工作区 Schema v1 → v2 迁移**（`src-tauri/src/workspace.rs`、`src/domain/workspace/types.test.ts`）：验证 v1 备份（`.json.v1.bak`）并无损升级到 v2、SSH 与 `localPty` 混合分屏往返、非法本地引用拦截与环境变量/秘密字段剥离。
- **前端领域与状态控制**（`src/domain/local/types.test.ts`、`src/features/sessions/useSessionController.test.ts`、`src/features/workspace/WorkspaceView.test.ts`）：验证默认本地终端解析、本地配置校验、本地会话重启状态及 `newlyAttachedSftpPanes` 不对 `localPty` 自动弹出 SFTP 面板。

## 本地 CI 与安全检查

- 同步递增应用版本至 `0.1.0-21` 并通过 `npm run release:version`；
- 完整通过 `npm run release:test`（`oxlint`、`vitest`、`tsc -b && vite build`、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`）；
- 通过 `npm run release:audit` 安全扫描，确认无秘密泄漏。
