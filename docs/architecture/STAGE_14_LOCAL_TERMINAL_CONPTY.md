# 阶段 14 架构：本地终端（ConPTY）与多后端会话抽象

## 统一会话后端与 `SessionRegistry`

- `SessionRegistry`（`src-tauri/src/session.rs`）将原先 `Mock | Ssh` 二态结构演进为 `SessionBackend::{Mock, Ssh, LocalPty}`，并统一在 `SessionState` 中携带 `backend: SessionBackendKind`（`ssh` | `localPty`）。
- 高频终端输入通过 `SessionRegistry::write_data` 经有界通道（容量 128）分别派发至 `SessionCommand::Data` 或 `LocalPtyCommand::Data`；`resize`、`close` 与退出阶段的 `close_all_bounded` 同步覆盖本地与 SSH 会话。
- 所有 SSH 专属命令（`list_remote_directory`、文件操作、传输任务、`collect_metrics`、`start_tunnel`）在命中 `LocalPty` 会话时通过 `ssh_commands` / `send` 统一拒绝并返回 `LOCAL-PTY-UNSUPPORTED`。

## Windows ConPTY 生命周期与资源清理

- `src-tauri/src/local_pty.rs` 在 Windows 下直接通过现有 `windows-sys` 调用 `CreatePseudoConsole`、`ResizePseudoConsole`、`ClosePseudoConsole`、`UpdateProcThreadAttribute(PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE)` 与 `CreateProcessW`，未引入额外第三方 PTY crate。
- `CreateProcessW` 显式设置 `STARTF_USESTDHANDLES` 与 `INVALID_HANDLE_VALUE`（配合 `bInheritHandles = 0`），避免父进程重定向管道污染子进程标准句柄；`CreatePseudoConsole` 返回后父进程立即释放多余管道端，读取线程（`terminalt-pty-read`）在下游关闭后继续排空管道直至 EOF，防止 `ClosePseudoConsole` 阻塞。
- 子进程归入配置了 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 的 Windows Job Object；关闭时先释放写通道与伪终端句柄并等待 250 ms，超时后调用 `TerminateJobObject`（及 `TerminateProcess` 兜底）并再等待 250 ms，确保退出阶段有界完成。
- 诊断日志仅记录会话 ID、Shell 类型、配置 ID 与退出原因码，绝不写入附加环境变量、启动参数或终端输出正文。

## 本地配置与工作区 Schema v2

- 新增 `LocalProfileStore`（`local-profiles.json`，`schemaVersion: 1`）使用原子写持久化自定义本地配置与默认 Shell ID，拒绝更高版本 schema 且不覆盖原文件。
- `workspace.json` 升级至 `schemaVersion: 2`（`src-tauri/src/workspace.rs` 与 `src/domain/workspace/types.ts`）：`RestorableSessionRef` 新增 `backendType`（默认 `ssh`）与 `localProfileId`；加载 v1 文件时自动保留 `.json.v1.bak` 备份后原子升级，拒绝未知字段或非法跨后端引用。
