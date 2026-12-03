# 阶段 17 架构：全维度监控、会话录制与批量运维增强

## 多维度监控与进程管理（`metrics.rs` / `ssh_client.rs` / `session.rs`）

- **独立 SSH `exec` 通道与有界并发**：
  - `run_ssh_exec_channel` 在既有 `client::Handle<VerifiedHandler>` 上按需打开独立 `session` 通道执行远程命令，同时记录 `ExitStatus` 与 `Eof`，直至对端关闭或同时收到 `ExitStatus + Eof` 后再结束读取，避免截断尾部输出字节；超时或取消时显式关闭通道。
  - `ssh_client::run_ssh_session` 内置容量为 8 的 `tokio::sync::Semaphore`（`exec_limiter`）与 `tokio::task::JoinSet` 托管监控采集、进程管理及批量 `exec` 任务，保证高并发后台采样不会阻塞交互式 PTY 数据流或 SFTP 工作线程，并在会话结束时立即 `abort_all` 与排空。
- **增量差值采样状态（`MetricsSessionState`）**：
  - 每条 SSH 会话维护上次采集时间戳、`/proc/stat` 总核及每核计数、`/proc/diskstats` 整盘读写扇区数以及 `/proc/net/dev` 网卡字节计数。
  - Linux 首次采样返回 `sampleMode: "pending"`（前端在 1.2 秒后自动补采一次以获得精确 CPU 与吞吐差值），后续采样基于真实时间差精确计算百分比和 B/s 速率，仅统计整盘设备避免分区重复累计，并过滤 `tmpfs`/`devtmpfs`/`overlay` 等伪文件系统。
  - macOS（`Darwin`）与 BSD 主机自动走降级探测分支，无可用指标时返回 `MONITOR-UNSUPPORTED`。
- **安全进程信号边界**：
  - `list_remote_processes` 限制单次返回最多 500 条进程记录（输出上限 256 KiB）；`signal_remote_process` 仅接受枚举信号（`TERM`/`KILL`/`HUP`/`INT`）与 `u32` PID，后端硬性拦截 `pid < 2`（`MONITOR-PROCESS-PROTECTED`），不拼接任意用户输入到 Shell。

## 物理隔离的会话日志与 `.cast` 录制（`session_log.rs` / `local_pty.rs`）

- **路径安全与诊断日志物理隔离**：
  - `SessionLogRegistry` 在初始化时绑定 `app_data_dir` 与 `diagnostics_dir`。用户每次开启日志、`.cast` 录制或导出回滚缓冲前，必须经 `validate_user_output_path` 校验父目录存在并规范化路径，若目标位于 `diagnostics_dir` 或 `app_data_dir` 内部则以 `SESSION-LOG-ISOLATION-VIOLATION` 拒绝。
- **零阻塞异步写入管线**：
  - 每次开启记录创建容量为 256 的有界 `mpsc` 通道与独立后台写文件协程。`ssh_client` 与 `local_pty` 在向前端发送终端字节输出时仅调用非阻塞 `try_send` 投递输出块，通道满载只递增 `dropped_chunks` 计数，绝不反压卡死实时终端；同时仅采集终端输出与 PTY `resize` 事件，不记录键盘输入原语。
  - `.cast` 格式严格遵循 asciinema v2 NDJSON 规范（首行元数据头 + `[elapsed, "o" | "r", payload]` 事件行），`read_cast_recording` 限制文件 ≤ 32 MiB 且事件 ≤ 500,000 条，非法格式返回 `SESSION-LOG-CAST-INVALID`。
  - 会话断开或应用 `shutdown_runtime` 阶段调用 `stop_session` / `stop_all_bounded(2s)` 有界刷盘并释放所有文件句柄。

## 并行批量 `exec` 与快速命令资产升级（`lib.rs` / `quick_commands.rs`）

- **并行批量执行聚合契约（`batch_exec_remote_commands`）**：
  - 在命令边界校验 `1..=50` 个去重会话 ID、非空且 ≤ 16 KiB 无 NUL 字节的命令文本与 `1..=300` 秒超时，并在 `OperationRegistry` 注册全局取消信号。
  - 使用并发度上限 20 的异步扇出按输入顺序汇总每个节点状态（`Succeeded` / `Failed` / `TimedOut` / `Disconnected` / `Unsupported` / `Cancelled`）；其中 `SESSION-NOT-FOUND` 归类为 `Disconnected`，`LOCAL-PTY-UNSUPPORTED` 归类为 `Unsupported`，只有退出码为 0 的实网连接节点才计入 `succeeded`。诊断日志仅记录数量、成功计数与耗时，不记录命令内容与回显正文。
- **快速命令 Schema v2 与前端增强**：
  - `QuickCommandStore` 兼容加载 Schema v1 并自动升级为 v2，支持分组约束校验、主机/分组关联标签（`connectionIds` / `connectionGroupIds`）及导入导出原子落盘（导入严格校验秘密参数不得携带默认值）。
  - 前端 `TerminalView` 通过 `onWriteParsed` + `registerDecoration` 仅在普通缓冲区应用经过异常捕获的 `#RRGGBB` 高亮规则（最多保留 400 个活跃装饰），并借助 `onBell` 与指令周期跟踪驱动系统级与工作区提示；`WorkspaceView` 通过状态机保证实时键入广播在标签切换或可用窗格不足时安全退出。
