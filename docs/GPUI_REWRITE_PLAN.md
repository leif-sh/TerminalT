# TerminalT GPUI 重构方案与排期

## 1. 目标与策略

在当前仓库根目录下建立 Cargo Workspace，将原有 Tauri + React 应用（`src/` 与 `src-tauri/`）保持原样作为行为对照基准（通过 `exclude = ["src-tauri"]` 隔离），抽离零 Tauri 依赖的 `crates/terminalt-core` 后端引擎，并逐步构建 `crates/terminalt-terminal` 与 `crates/terminalt-gpui` 原生桌面端。

## 2. 功能边界

### 2.1 保留功能

- **连接与协议**：SSH-2（密码 / 私钥 / OpenSSH 用户证书 / FIDO2 `sk-*` Agent / `keyboard-interactive` / 跳板机 / 代理 / Known Hosts / Windows 凭据管理器 / `~/.ssh/config` 导入 / 密钥生成与公钥部署）、Windows 本地终端（ConPTY、Shell 探测与自定义配置）。
- **工作区与桌面集成**：
  - 多标签与混排分屏（Zoom Pane、窗格互换、快捷键与命令面板、中英双语 `zh-CN` / `en-US`）。
  - 多窗口标签分离/合并（GPUI 共享 `App` 上下文，通过 `Entity<WorkspaceTab>` 零拷贝迁移，保留上限 8 个独立窗口与 `merging` 防误杀语义）。
  - 系统托盘（`tray-icon` + `muda`：显示/隐藏、收藏连接快捷入口、关闭最小化到托盘、退出）。
  - Win32 全局热键呼出/隐藏（复用 `RegisterHotKey` 独立消息线程与解析器）及 **Quake 顶部下拉模式**（当前显示器顶部居中 92% × 48%、置顶显隐切换）。
- **轻量 SFTP 与方案 3 可插拔远程编辑器**：
  - 目录浏览、实时筛选与多列排序、路径书签、批量上传/下载、传输队列与冲突确认、OSC 7 终端目录跟随。
  - 外部编辑器自动回传联动（复用 `remote_watch.rs`：隔离临时目录、SHA-256 变更检测、版本基线防静默覆盖）。
  - 内置编辑器采用“固定业务外壳 `RemoteEditorHost` + 可插拔内核 `EditorBackend`”：首期提供极简纯文本编辑（`PlainTextEditor`），并通过 `#[cfg(feature = "rich-editor")]` 预留后续接入 `gpui-component` 等三方代码编辑器的切换接口。
- **会话日志**：复用 `session_log.rs`（实时落盘、物理路径隔离、有界队列、可选剥离 ANSI、滚动缓冲导出）。
- **服务器资源监控与进程管理**：复用 `metrics.rs`（CPU 总览与分核、内存/Swap、磁盘/IO、网卡速率、GPUI Canvas Sparkline 趋势图、进程列表与信号控制）。
- **基础设置与诊断**：连接资产树（Schema v4 兼容）、设置、脱敏诊断日志。

### 2.2 明确舍弃功能

- 串口 / COM 控制台（`serial.rs`）
- SSH 端口转发 / 隧道（`tunnel.rs`）
- 批量并行 `exec` 与分屏广播运维
- Docker / Kubernetes 容器快捷入口（`containers.rs`）
- `.cast` 录制回放播放器 UI
- 重型内置 CodeMirror 6 编辑器（由方案 3 替代）

## 3. Cargo Workspace 结构

```text
TerminalT/
├── Cargo.toml                  # members = ["crates/terminalt-core"], exclude = ["src-tauri"]
├── src/                        # 原有 React 前端（保留作对照）
├── src-tauri/                  # 原有 Tauri 后端（保留作对照，独立 Cargo.lock）
└── crates/
    ├── terminalt-core/         # M0：纯 Rust 领域与协议引擎（零 UI / 零 Tauri 依赖）
    ├── terminalt-terminal/     # M1：alacritty_terminal 封装、GPUI 网格渲染与 Windows IME
    └── terminalt-gpui/         # M1-M6：GPUI 桌面应用（主壳、连接、SFTP/编辑器、监控、托盘/热键/Quake）
```

### 3.1 `terminalt-core` 设计要点

- 统一门面 `CoreServices`：集中持有 `SessionRegistry`、`OperationRegistry`、`AssetStore`、`KnownHostsStore`、`AuthenticationBroker`、`ConnectionPool`、`TransferRegistry`、`TransferLimiter`、`TransferConflictBroker`、`RemoteWatchRegistry`、`LocalProfileStore`、`SftpBookmarkStore`、`SettingsStore`、`WorkspaceStore`、`QuickCommandStore`、`SessionLogRegistry`、`DiagnosticLog` 与 `Arc<dyn EventSink>`。
- 显式 `tokio::runtime::Handle`：所有后台任务派生（含 `ConnectionLease::drop` 与 `TransferRegistry` 持久化写入器）均通过存储的 runtime handle 执行，防止从 GPUI UI 线程调用或释放对象时 panic。
- 非阻塞有界事件通道：`ChannelEventSink` 基于有界 `tokio::sync::mpsc::Sender<CoreEvent>` 与 `try_send`，统计丢弃计数，避免慢 UI 消费者阻塞 SSH/PTY/SFTP IO。
- 安全边界：保持 `docs/rust-backend-development-guidelines.md` 的全部规则（输入校验、路径保护、URL 校验、主机密钥校验、`zeroize` 秘密清理、脱敏诊断、有界关闭 `shutdown_bounded`）。
- 数据兼容：沿用 `connections.json`（Schema v4，保留 `tunnels` 字段反序列化兼容）、`known_hosts.json`、`settings.json`、`workspace.json`、`quick-commands.json`、`transfers.json`、`sftp-bookmarks.json`、`local-profiles.json`、`remote-edit-temp` 与 `logs`。

### 3.2 方案 3 可插拔编辑器接口

```rust
pub struct EditorDocument {
    pub text: String,
    pub language_hint: Option<String>,
    pub read_only: bool,
}

pub enum EditorEvent {
    ContentChanged,
    SaveRequested,
}

pub enum EditorBackend {
    Plain(Entity<PlainTextEditor>),
    #[cfg(feature = "rich-editor")]
    Rich(Entity<RichEditorAdapter>),
}
```

`RemoteEditorHost` 独占 `read_remote_text`/`save_remote_text`、1 MiB 截断只读保护、UTF-8/BOM 与 LF/CRLF 转换、未保存关闭确认与 `remote_watch.rs` 外部编辑冲突处理。后续启用 `--features rich-editor` 即可零侵入替换编辑器内核。

## 4. 里程碑与排期

### M2 进度（开发中，0.1.0-31）

- GPUI 继续使用独立的 `TerminalT-GPUI-Dev` 数据目录。资产侧栏按名称、主机、用户、分组和标签筛选，支持刷新、收藏与连接。跳板机必须已有可信指纹。
- `Ctrl+Shift+N` 打开直连，Tab 切换字段，`Ctrl+S` 保存密码型连接到默认分组，密码不落盘。`Ctrl+Shift+F` 聚焦筛选，方向键选择，Enter 连接或提交临时凭据。
- 核对首次指纹后用 `Ctrl+Enter` 信任，变更指纹需单独点击确认替换。Esc 取消。新会话成功建立后才关闭旧会话。
- 直连字段聚焦时用 `Ctrl+Shift+I` 切换密码与交互认证，保存时保留所选方式。交互认证每轮显示连接和目标，Tab / Shift+Tab 切换问题，Enter 前进或提交，Esc 取消。服务器决定各项是否回显。
- 资产树支持分组新建、改名、调整父级与折叠，搜索时显示匹配路径。筛选框聚焦时用方向键选行，Enter 展开分组或连接，F2 编辑。连接可修改名称、备注和所属分组。删除需二次确认，删除分组后连接移至父分组或默认分组。
- 核心层已通过本机 SSH 回环测试。运行 `cargo test -p terminalt-core keyboard_interactive_core` 可复验首次指纹检查、两轮明文与隐藏输入、过期回答拒绝、第二轮取消、认证失败后重试和终端输出。取消与拒绝均不写入首次信任记录。
- 运行 `cargo test -p terminalt-gpui keyboard_flow` 在 800×600 的 GPUI 测试窗口中使用模拟按键和本机 SSH 服务器验证直连、字段切换、首次指纹确认、第二轮取消、重试登录和终端焦点恢复。测试使用临时目录与临时主机密钥。
- Windows 交互桌面单独运行 `cargo test -p terminalt-gpui native_dpi_flow -- --ignored --nocapture`。本机原生窗口已通过 96 → 120 → 144 → 96 DPI 消息回归。800×600 逻辑视口中，打开直连、Tab 切换和 Esc 返回终端的焦点均正确，表单打开与关闭时网格分别稳定为 74×24 和 74×26。测试按首次测量值对比各档网格。
- 该测试只向自身窗口发送 `WM_DPICHANGED`，不修改系统设置。仍需在系统实际缩放 100% / 125% / 150% 下目视检查文字清晰度、裁切和焦点描边。

| 阶段 | 核心目标 | 常规估算 | AI 协同估算 | 退出门禁 |
| --- | --- | --- | --- | --- |
| **M0** | Workspace 骨架与 `terminalt-core` 抽离（含 `metrics`、`session_log`、`remote_watch`） | 3.5～4.5 天 | 1.5～2 天 | `cargo fmt/clippy/test` 全绿、零 `tauri` 依赖、`src-tauri` 未破坏 |
| **M1** | `terminalt-terminal` 垂直切片（`alacritty_terminal` + GPUI Element + Windows IME） | 6～8 天 | 3～4 天 | 60fps 刷屏、中文 IME 候选框定位、选区复制粘贴/滚动/Resize 正常 |
| **M2** | 主壳、深色蓝黑主题与连接资产管理 | 6～8 天 | 3～4 天 | 100%/125%/150% DPI 达标；全键盘完成连接、指纹确认、认证与取消 |
| **M3** | 多标签、混排分屏、多窗口分离/合并与会话日志 UI | 5.5～7 天 | 3～3.5 天 | 分离/合并不断线不丢历史；上限 8 窗与释放正常；日志落盘与 ANSI 剥离通过 |
| **M4** | 轻量 SFTP 与方案 3 可插拔远程编辑器 | 5～7 天 | 2.5～3.5 天 | 批量传输/冲突/OSC 7、1 MiB 只读与外部编辑冲突防覆盖、`EditorBackend` 替换测试通过 |
| **M5** | 服务器监控与进程管理 | 3～4 天 | 1.5～2 天 | 连续采样 30 分钟无泄漏；关闭会话自动停止采集 |
| **M6** | 系统托盘、全局热键、Quake 模式、设置、i18n 与打包 | 6～7.5 天 | 2.5～3.5 天 | 托盘最小化/恢复、热键与 Quake 顶部下拉切换、退出有界清理与安装包验收通过 |

### M3 进度（开发中，0.1.0-32）

- GPUI 已支持多标签终端。每个标签拥有独立的终端历史、标题、CWD、状态和会话 ID，后台输出按会话路由，不会串到当前标签。
- `Ctrl+Shift+T` 新建本地标签，`Ctrl+Tab` / `Ctrl+Shift+Tab` 切换，`Ctrl+Shift+W` 关闭当前标签。连接成功后打开新标签，旧会话保持在线。关闭启动中的标签会回收迟到的会话。
- `cargo test -p terminalt-gpui keyboard_flow` 已验证本地与 SSH 标签并存、后台输出隔离、切换焦点和逐标签关闭。
- 待完成标签拖拽排序、分屏布局、窗口分离/合并和会话日志 UI。
