# 阶段 16 开发文档：SFTP 深度工作流与现代远程编辑器

## 阶段目标

在阶段 9（基础目录树、批量传输与权限管理）、阶段 12（基础远程文本编辑器）及阶段 14～15 的多后端与连接能力之上，将 TerminalT 的 SFTP 文件管理、传输调度控制与远程文本编辑能力升级为面向高频率运维与研发场景的生产级工作流，达到“现代终端 + 文件传输 + 轻量远端编辑器”一体化控制台体验。

## 主要功能范围

### 1. 传输队列控制与交互式冲突决策

- **单任务及批量暂停/恢复**：
  - 支持单个传输任务的暂停（`pause_transfer`）与恢复（`resume_transfer`），以及按会话维度一键暂停全部/恢复全部（`pause_all_transfers`、`resume_all_transfers`）。
  - 通过 `.part` 临时分片结合同会话/同文件校验点（校验源文件大小与修改时间及已写入 `.part` 长度）实现断传后的精确 `seek` 续传；任务取消或会话关闭时主动清理 `.part` 残留，并立即释放并发许可与文件句柄。
- **完整交互式冲突确认（`TransferConflictPolicy::Ask`）**：
  - 引入 `TransferConflictBroker` 与 `"transfer-conflict"` Tauri 事件：当传输冲突策略选择“每次询问”且目标文件已存在时，传输状态切至 `WaitingConflict` 并弹窗展示双方路径、大小与修改时间。
  - 用户通过 `respond_transfer_conflict` 选择覆盖（`Overwrite`）、跳过（`Skip`）、自动重命名（`Rename`）或取消（`Cancel`），并可选“本次任务全部应用（`applyToAll`）”。支持 300 秒确认超时（`SFTP-CONFLICT-TIMEOUT`）、取消任务/关闭会话清理以及陈旧提示防护（`SFTP-CONFLICT-STALE`）。
- **全局并发调度与单任务限速**：
  - 全局传输并发控制由 `TransferLimiter` 动态调节，支持在通用设置及传输面板实时调整为 `1～8`（默认 `3`）；
  - 新增 `set_transfer_bandwidth_limit` 与默认传输带宽上限设置（`0～1_000_000` KB/s，`0` 表示不限速），分块传输过程随 `Paused` / `Cancelled` 信号即时响应中断。

### 2. SFTP 文件管理生产力提升

- **实时目录筛选与多列排序**：支持按文件名即时过滤（`viewState.ts`），以及按名称、大小、修改时间、权限（`name` / `size` / `modifiedAt` / `permissions`）升降序排列，且目录始终优先。
- **持久化路径书签**：新增 `SftpBookmarkStore`（持久化至应用数据目录 `sftp-bookmarks.json`，Schema v1），支持保存/删除/列出全局书签或绑定特定 `connectionId` 的常用路径书签（`list_sftp_bookmarks`、`save_sftp_bookmark`、`delete_sftp_bookmark`），一键直达目标目录。
- **本地 + 远端双栏模式（Dual Pane）**：
  - SFTP 面板新增 `tree | directory | dual` 三种视图切换；
  - 后端新增 `list_local_directory`（支持 Windows 盘符根目录列举）与 `create_local_directory`，双栏模式支持本地目录浏览、新建本地目录、双向一键传输按钮、本地条目拖拽到远端上传、远端条目拖拽到本地目录下载；单栏模式同步保留拖拽区域快捷下载。
- **Follow Terminal CWD（终端目录跟随）**：
  - 在 `TerminalView.tsx` 注册 xterm.js `registerOscHandler(7, ...)`，经严格的不可信 URI 解析器 `parseOsc7Path`（`src/features/sftp/osc7.ts`，仅允许 `file://`、校验 UTF-8 百分比解码、拦截控制字符/空字节/反斜杠、归一化 `.` 与 `..` 路径段）解析远端工作目录。
  - SFTP 面板提供开关控件（默认关闭），开启后对活动 SSH 会话的目录变化进行防抖并自动切换远端列表位置；对本地 ConPTY 会话同样沿用后端 `LOCAL-PTY-UNSUPPORTED` 边界隔离。
- **符号链接、归属修改与快捷路径复制**：
  - 新增 `create_remote_symlink`（遵循 OpenSSH `sftp-server` 协议字段顺序先传目标路径后传链接路径）、`change_remote_ownership`（调整远端 `uid` / `gid`）及界面“复制完整路径”按钮。

### 3. 现代远程代码编辑器与外部编辑器联动

- **CodeMirror 6 远程编辑器（`RemoteCodeEditor.tsx`）**：
  - 替代原原生 `<textarea>`，按远程文件路径自动识别语言并启用语法高亮（JavaScript/TypeScript、JSON、Python、YAML、XML、HTML、CSS、Markdown、SQL、Rust、Shell、Nginx、TOML、INI/Env、Dockerfile 及纯文本）。
  - 支持行号显示、括号匹配、深色主题（对齐终端蓝黑视觉规范）、内置查找替换（`Ctrl+F`）、`Ctrl+S` 保存。
  - **大文件只读截断预览与编码/换行符控制**：超过 1 MiB 的远程文本返回 `truncated = true`、`readOnly = true` 与 `totalSize` 提示，禁止半截覆盖写回；工具栏实时展示文件编码（`UTF-8` / `UTF-8 BOM`）及换行符状态（`LF` / `CRLF` / `Mixed`）并支持一键切换换行风格后保存。
- **外部编辑器联动与安全同步（`remote_watch.rs`）**：
  - 新增 `RemoteWatchRegistry` 与相关 IPC（`open_remote_in_external_editor`、`list_remote_watches`、`resolve_remote_watch_conflict`、`close_remote_watch`）。
  - 将远程文件原子拉取至应用数据目录下当次运行隔离的临时目录 `<app_data_dir>/remote-edit-temp/run-<uuid>/<watch-id>/<sanitized-filename>`（启动时自动清扫遗留旧目录），并通过结构化参数无 Shell 拼接地拉起系统关联程序或通用设置中配置的外部编辑器命令。
  - 异步轮询与 SHA-256 变更检测触发写回前强制核验基线版本：若远端自打开以来已被其他客户端修改，则返回冲突态与 `SFTP-WATCH-CONFLICT`，**绝不静默覆盖**，由界面提示用户明确选择“覆盖远端（`Overwrite`）”或“重新拉取远端（`Reload`）”；关闭监听、会话关闭或应用有限超时退出时均自动清理对应临时目录。

## 退出条件

- `npm run lint`、`npm test`、`npm run build`、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`、`npm run release:version`、`npm run release:audit` 与 `git diff --check` 全部通过。
