# 阶段 16 验收记录

## 自动化覆盖

- **SFTP 传输暂停/续传、交互冲突与回环协议集成**（`src-tauri/src/ssh_client.rs`）：
  - 基于本地 `russh` + `InMemorySftpHandler` Mock SFTP 服务端完成实网回路验证，覆盖：
    - 上传与下载暂停后断点续传（精确校验续传结果 SHA-256 与源文件一致，并在取消任务时自动清除 `.part` 临时分片）；
    - `TransferConflictPolicy::Ask` 交互式冲突弹窗往返、逐项决策、`applyToAll` 持久化到队列剩余项及冲突取消边界；
    - 超过 1 MiB 远程文本文件截断只读预览（`truncated = true`、`read_only = true`、`total_size` 准确）；
    - `create_remote_symlink`（OpenSSH 字段顺序）与 `change_remote_ownership`（`uid` / `gid` 修改）回环验证。
- **传输并发控制器、冲突经纪器与路径书签**（`src-tauri/src/transfer_registry.rs`）：
  - 验证 `TransferLimiter` 动态调整并发上限（`1..=8`）与许可释放唤醒、陈旧及任务不匹配冲突响应返回 `SFTP-CONFLICT-STALE`、取消/会话退出清理、任务重启持久化将遗留 `Paused` 态转为可重试失败，以及 `SftpBookmarkStore` 增删查与按 `connectionId` 过滤。
- **外部编辑器联动与本地目录浏览**（`src-tauri/src/remote_watch.rs`、`src-tauri/src/settings.rs`）：
  - 验证临时文件名与 Windows 保留名净化、本地目录列表与新建目录验证；
  - 验证 `RemoteWatchRegistry` 本地保存自动回传、远端变更触发 `SFTP-WATCH-CONFLICT` 不静默覆盖、选择 `Overwrite`/`Reload` 后恢复同步，以及关闭监听后临时目录彻底回收；
  - 验证新增通用设置字段（`transferMaxConcurrency`、`transferBandwidthLimitKbps`、`externalEditorCommand`）边界与非法控制字符拦截。
- **前端 OSC 7 解析、SFTP 视图状态与通用设置**（`src/features/sftp/osc7.test.ts`、`src/features/sftp/SftpPanel.test.ts`、`src/domain/terminal/settings.test.ts`）：
  - 验证 OSC 7 UTF-8 百分比路径与 `..` 归一化，拒绝非 `file://`、`%00`、反斜杠与超长路径；
  - 验证目录过滤、多列排序、换行符识别与转换、基于路径的 CodeMirror 语言识别以及通用设置默认边界。

## 本地 CI 与安全检查

- 同步递增应用版本至 `0.1.0-23` 并通过 `npm run release:version`；
- 完整通过 `npm run release:test`（`oxlint`、`vitest`、`tsc -b && vite build`、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`）；
- 通过 `npm run release:audit` 安全扫描与 `git diff --check`，确认无硬编码凭据、无路径/命令注入风险及无格式异常。
