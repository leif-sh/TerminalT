# 阶段 16 架构：SFTP 深度工作流与现代远程编辑器

## 传输队列调度与冲突协商（`transfer_registry.rs` / `session.rs` / `ssh_client.rs`）

- **动态全局并发许可（`TransferLimiter`）**：
  - 将传输并发信号量从固定值演进为基于 `Mutex<LimiterState> + tokio::sync::Notify` 的动态许可池，允许在不中断已发放许可的前提下实时更新 `max`（夹紧在 `1..=8`，默认 `3`），由 `load_settings`、`save_settings` 与 `set_transfer_concurrency` 共同驱动同步。
- **交互式冲突经纪器（`TransferConflictBroker`）**：
  - `prompt_conflict_decision` 为当次冲突生成唯一 `prompt_id` 并通过 `"transfer-conflict"` 事件推向前台弹窗，后台任务在 `oneshot::Receiver`、300 秒超时定时器以及 `watch::Receiver<TransferSignal>`（取消/会话结束）三者之间使用 `tokio::select!` 竞态等待。
  - `respond_transfer_conflict` 强绑定 `(prompt_id, task_id)`，逾期或任务不匹配均返回 `SFTP-CONFLICT-STALE`；会话退出或应用关闭时主动清理全部挂起条目。
- **可校验的 `.part` 断点续传与实时带宽节流**：
  - 上传与下载状态在运行期间记录 `ResumeCheckpoint`（含目标路径与源文件大小/修改时间戳）；任务自 `Paused` 恢复时重新核验源文件元数据未漂移且 `.part` 体积处于 `[0, source_size]`，随后通过不带 `TRUNCATE` 标志的写打开模式 + `AsyncSeek`（`SeekFrom::Start(offset)`）接续传输。
  - 每一块 64 KiB IO 后结合任务级 `bandwidth_limit_kbps`（实时可调）计算节流睡眠，并用短周期 `select!` 监听暂停与取消信号，保证 1 秒内响应中断、释放并发槽与句柄；取消或会话退出时清除 `.part` 临时文件。

## SFTP 生产工作流与安全边界（`ssh_client.rs` / `remote_watch.rs` / `osc7.ts`）

- **OpenSSH SFTP 符号链接与归属协议约定**：
  - 针对 `russh-sftp` 2.4.0 的 `SftpSession::symlink` 与 OpenSSH `sftp-server`（PROTOCOL §4.1）之间的字段顺序差异，`create_remote_symlink` 显式按照 OpenSSH Wire 顺序传递 `(target_path, link_path)`，并在同进程 `InMemorySftpHandler` 回环服务端完成等价校验；`change_remote_ownership` 在获取目标当前属性后仅替换 `uid` / `gid` 再写回。
- **Follow Terminal CWD（OSC 7）不可信输入净化**：
  - `src/features/sftp/osc7.ts` 中的 `parseOsc7Path` 将终端转义流中的 `OSC 7` 负载视作完全不可信输入：限定长度上界、强制要求 `file://` 协议头、捕获非法百分号编码异常、拒绝空字节/反斜杠/ASCII 控制字符并手动归一化 `.` 与 `..`，绝不将未净化字符串拼入命令或路径参数。
- **书签与本地浏览**：
  - `SftpBookmarkStore` 复用阶段 5 原子写落盘模式持久化 `sftp-bookmarks.json`（Schema v1）；本地文件系统浏览 `list_local_directory` 在路径为空且处于 Windows 盘符视图下回落为可用盘符列表，并经 `spawn_blocking` 执行阻塞式 `std::fs` 调用，避免阻塞 Tokio 异步工作线程。

## 现代编辑器与外部编辑器联动（`RemoteCodeEditor.tsx` / `remote_watch.rs`）

- **前端编辑器隔离与大文件只读契约**：
  - `read_remote_text` 在远端读取超过 1 MiB 上限的文本文件时截断返回前 1 MiB 有效文本，并标记 `truncated = true`、`read_only = true` 与 `total_size`；`RemoteCodeEditor.tsx` 在只读模式下禁用编辑与保存，从源头防止对大文件的截断误覆盖。
  - `RemoteCodeEditor` 使用 `@codemirror/state` 的 `Compartment` 挂载动态语言扩展，配合终端一致的深蓝黑语法高亮主题与搜索面板，支持 `UTF-8` / `UTF-8 BOM` 识别及 `LF` / `CRLF` 转换写回。
- **外部编辑器监听与无覆盖冲突保护（`RemoteWatchRegistry`）**：
  - `RemoteWatchRegistry` 为当次进程创建独立隔离目录 `remote-edit-temp/run-<uuid>`，启动前异步清扫早期遗留 `run-*` 目录，并在内部文件名清理（剔除路径分隔符、控制字符与 Windows 保留名 `CON`/`NUL` 等）后落盘预览副本。
  - 若用户在设置中配置了 `externalEditorCommand`，通过拆词解析的可执行程序与参数数组 + 临时文件路径参数直接调用系统进程（拒绝 `\r`、`\n`、`\0` 且不经由 `cmd /C` 或 Shell 拼接）；未配置时使用系统默认文件打开方式。
  - 后台巡检仅对比元数据（`mtime` 与文件长度）变化后的文件 SHA-256 哈希，确认确实发生内容变动后携带当初拉取记录的 `expected_version` 发起 `save_remote_text(..., overwrite: false)`。若远端版本已变更（`REMOTE-EDIT-CONFLICT`），状态转入 `Conflict` 与错误码 `SFTP-WATCH-CONFLICT`，等待用户通过界面决策 `Overwrite` 或 `Reload`；应用关闭阶段由 `shutdown_runtime` 调用 `shutdown_bounded(2s)` 有界退出并清扫所有临时目录。
