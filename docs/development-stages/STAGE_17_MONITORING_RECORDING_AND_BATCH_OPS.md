# 阶段 17 开发文档：全维度监控、会话录制与批量运维增强

## 阶段目标

在阶段 12（基础运维生产力）、阶段 14（本地 ConPTY 与多后端会话抽象）和阶段 15～16（SSH 进阶协议、资产升级与 SFTP 深度工作流）之上，完善面向日常运维与多机管理的全维度主机监控、审计级终端会话日志与 `.cast` 录制回放、终端关键字高亮与完成提醒，以及分屏实时键入广播与并行批量命令执行能力。

## 主要功能范围

### 1. 全维度服务器监控与进程管理

- **独立监控服务模块（`metrics.rs`）**：
  - 将原内置于 `ssh_client.rs` 的监控采集与解析逻辑拆分为独立 `src-tauri/src/metrics.rs`，通过独立 SSH `exec` 通道执行无睡眠非阻塞采集脚本，与交互式 PTY 输入通道及 SFTP 工作线程严格隔离。
  - **Linux 全面采集**：基于前后两次 `/proc/stat` 采样差值计算总体及逐核心 CPU 使用率（以及 user/system/iowait 占比），同时采集主机信息（发行版、内核、主机名、架构、IP、核心数）、系统负载、内存与可用容量、挂载点磁盘容量（过滤 `tmpfs`/`devtmpfs`/`overlay` 等伪文件系统）、整盘磁盘读写速率（`/proc/diskstats`）及网卡实时 Rx/Tx 吞吐速率（`/proc/net/dev`）。
  - **macOS / BSD 降级兼容**：兼容 `Darwin`（`sw_vers`、`vm_stat`、`sysctl`、`top`、`df -P -k`、`netstat -ibn`）与 FreeBSD/OpenBSD/NetBSD 远程 SSH 主机；非支持环境返回稳定错误码 `MONITOR-UNSUPPORTED`。
- **按需进程管理视图**：
  - 仅在用户主动打开/刷新进程视图时调用 `list_remote_processes`（按 CPU 与 RSS 内存排序，上限 500 条），支持前端搜索与排序。
  - 支持发送 `TERM` / `KILL` / `HUP` / `INT` 信号（`signal_remote_process`），后端强制拒绝 `pid < 2`（`MONITOR-PROCESS-PROTECTED`），前端必须通过 `ConfirmDialog` 二次确认。
- **前端轻量 SVG 实时趋势图表（`MonitorView.tsx` / `SparklineChart.tsx`）**：
  - 保留近 30 次采样的 CPU、内存与网络吞吐环形历史，使用原生轻量 SVG 折线面积图呈现；本地 ConPTY 会话显式提示 `LOCAL-PTY-UNSUPPORTED`；关闭面板或会话断开时立即停止轮询与远端采集。

### 2. 会话日志、asciinema v2（`.cast`）录制回放与终端触发器

- **物理隔离的会话输出日志与 `.cast` 录制（`session_log.rs`）**：
  - 支持按会话手动开启/停止纯文本输出日志（可选剥离 ANSI 转义序列）与 `asciinema v2`（`.cast`）标准格式录制，以及一键导出当前终端回滚缓冲（`export_session_scrollback`）。
  - 所有输出路径必须由用户显式指定且经严格校验，**物理禁止写入应用诊断日志目录或应用数据目录**（`SESSION-LOG-ISOLATION-VIOLATION`）；只记录终端输出流与窗口尺寸变化，绝不记录未回显的凭据输入或诊断内部信息。
  - 通过有界通道异步写入，通道满载时计数丢弃而不阻塞终端主输出流；会话退出或应用关闭时有界刷盘关闭文件句柄。
- **内置 `.cast` 回放器（`CastPlayerModal.tsx`）**：
  - 解析本地 `.cast`（v2）文件（`read_cast_recording`），使用只读 `xterm.js` 实例支持播放/暂停、0.5x/1x/2x/4x 倍速、2 秒最大空闲压缩开关与进度条拖拽跳转。
- **关键字高亮与任务完成/Bell 提醒（`highlights.ts` / `TerminalView.tsx`）**：
  - 设置新增终端关键字高亮规则（支持正则表达式/普通文本、大小写敏感、6 位 `#RRGGBB` 前景色与背景色，通过 xterm.js `Decoration` 在普通缓冲区安全渲染并限制最大装饰数）。
  - 支持终端 Bell 响铃提示（带防抖冷却）以及长耗时命令完成提醒（可配置阈值 `3～3600` 秒），界面展示轻量通知并支持后台标签提示。

### 3. 实时同步广播、并行批量执行与快速命令升级

- **分屏终端实时键入广播（`WorkspaceView.tsx`）**：
  - 当工作区活动标签页存在 2 个及以上已连接窗格时，支持开启工作区内实时键入同步广播，并在各个窗格标题栏勾选参与广播的成员。
  - 顶部常驻醒目警示条（提示目标窗格数与 `Esc` 一键退出），多行/长文本粘贴保护同步提示目标范围；切换标签、窗口失焦提醒或参与窗格不足 2 个时提供安全退出与防护。
- **并行非交互批量命令执行器（`BatchExecView.tsx` / `lib.rs`）**：
  - 新增 `batch_exec_remote_commands` 命令与取消支持（接入 `OperationRegistry`），通过独立 SSH `exec` 通道并行向最多 50 台（单批并发上限 20）目标 SSH 会话下发命令或脚本。
  - 独立汇总每个节点的退出码、耗时、状态（`Succeeded` / `Failed` / `TimedOut` / `Disconnected` / `Unsupported` / `Cancelled`）与可折叠 `stdout`/`stderr`（单节点输出上限保护并标注截断）；断开或不存在的会话绝不计入成功。
- **快速命令分组与资产导入导出（`quick_commands.rs` / `OperationsPanel.tsx`）**：
  - 快速命令持久化升级至 Schema v2（向后自动迁移 v1），支持命令所属分组 CRUD（新建、重命名、安全删除迁移至默认分组）、按主机/分组关联作用域过滤，以及快速命令 JSON 导入导出（持续禁止秘密参数持久化默认值）。

## 退出条件

- `npm run lint`、`npm test`、`npm run build`、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`、`npm run release:version`、`npm run release:audit` 与 `git diff --check` 全部通过。
