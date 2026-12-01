# TerminalT 控制台工具演进开发计划

> 文档状态：规划基线  
> 基线日期：2026-12-01  
> 当前版本：0.1.0-19  
> 承接基线：阶段 0～12（详见 [`TERMINALT_OVERALL_DEVELOPMENT_PLAN.md`](./TERMINALT_OVERALL_DEVELOPMENT_PLAN.md)）  
> 适用范围：Windows 桌面端统一控制台、SSH/SFTP 进阶能力与本地运维工作流

## 1. 文档目的

在阶段 0～12 已完成“本地优先 SSH/SFTP 客户端核心闭环”的基础上，本文档规划 TerminalT 迈向**成熟桌面控制台工具**的后续演进路线（阶段 13～18），明确：

- 当前作为综合控制台工具的功能缺口与优先级排序；
- 阶段 13～18 的功能范围、技术前置验证、主要改动模块、安全/恢复约束及验收标准；
- 跨阶段的数据 Schema 迁移、错误码域规划、性能预算与质量验收门槛。

本文档为总体演进规划。各阶段正式启动编码前，应按仓库约定在 `docs/development-stages/STAGE_N_*.md` 与 `docs/architecture/STAGE_N_*.md` 补充对应阶段的细化设计与契约说明。

## 2. 演进定位与当前基线

### 2.1 当前已交付能力（阶段 0～12）

TerminalT 当前版本（`0.1.0-19`）已完成以下核心链路：

- **SSH 会话与认证**：密码、RSA/ECDSA/Ed25519 私钥、口令保护私钥、keyboard-interactive（含 2FA）、每次询问及 Windows OpenSSH Agent 认证，首次指纹确认与指纹变更阻断；
- **网络路径与隧道**：HTTP CONNECT / SOCKS5 代理、可排序多跳跳板链、本地（`-L`）/远程（`-R`）/动态 SOCKS5（`-D`）隧道与生命周期管理；
- **终端与工作区**：多标签、横向/纵向分屏与模板、布局入口恢复、标签拖拽重排、关闭恢复、可配置自动重连、基础搜索与安全粘贴；
- **SFTP 与远程编辑**：文件树与目录双模式、递归上传下载与删除、Unix 权限管理、传输队列与取消重试、受限 UTF-8 远程文本编辑；
- **运维与交付**：参数化快速命令、侧栏广播与批量分发、基础 Linux 监控（uptime/load/memory）、版本化资产导入导出、脱敏诊断日志与签名自动更新。

### 2.2 作为控制台工具的主要缺口

对标成熟桌面控制台工具（Windows Terminal、Tabby、Termius、XTerminal、FinalShell 等），当前版本存在七大类核心缺口：

| 缺口域 | 现状边界 | 演进方向（对应阶段） |
| --- | --- | --- |
| 终端交互与渲染 | 仅接 `FitAddon` / `SearchAddon`；仅深浅两套主题；`Ctrl+W` 与 Shell 冲突；存在原生确认弹窗 | WebGL/WebLinks/Unicode11、正则搜索、主题库与环境色标、`Ctrl+K` 命令面板、可配置快捷键与统一弹窗（阶段 13） |
| 本地终端与多后端 | 纯 SSH-only，无本地 PowerShell / CMD / Git Bash / WSL 入口 | 抽象 `SessionBackend`，引入 Windows ConPTY 本地终端并与 SSH 混排分屏（阶段 14） |
| SSH 进阶与资产组织 | 无 `-A` 转发、启动命令、非 UTF-8 编码、公钥部署；仅单层分组，无 `~/.ssh/config` 导入与共享凭据 | Agent 转发、启动命令与编码支持、密钥管理、`~/.ssh/config` 导入、树形分组与共享凭据模板（阶段 15） |
| SFTP 控制与远程编辑 | 缺暂停/断点续传；`ask` 冲突策略直接报错中止；无双栏/CWD 联动；原生 `<textarea>` 编辑 | 暂停/续传、交互式冲突弹窗、双栏浏览与 Follow CWD、CodeMirror 6 与外部编辑器联动（阶段 16） |
| 监控、日志与批量运维 | 仅 Linux uptime/load/mem；无会话日志/录制；无分屏内键入广播与批量 `exec` 聚合 | CPU/磁盘/网络/进程监控与多系统兼容、会话日志与 `.cast` 录制、高亮/提醒、实时广播与批量执行器（阶段 17） |
| 窗口集成与扩展协议 | 缺窗格最大化、多窗口、托盘与全局热键；仅简体中文；无串口/容器快捷入口 | Zoom Pane、多窗口/托盘/Quake 热键、中英 i18n、串口/FIDO2/容器扩展（阶段 18） |

## 3. 总体路线图与依赖关系

```mermaid
flowchart LR
    S13["阶段 13 · P0<br/>终端体验、快捷键与命令面板"]
    S14["阶段 14 · P0<br/>本地终端 ConPTY 与多后端抽象"]
    S15["阶段 15 · P0/P1<br/>SSH 进阶协议与连接资产升级"]
    S16["阶段 16 · P1<br/>SFTP 深度控制与现代远程编辑器"]
    S17["阶段 17 · P1<br/>全维度监控、日志与批量运维"]
    S18["阶段 18 · P2<br/>多窗口/托盘、i18n 与扩展协议"]

    S13 --> S14
    S13 --> S15
    S14 --> S17
    S15 --> S16
    S15 --> S17
    S14 --> S18
    S16 --> S18
```

| 阶段 | 主题 | 优先级 | 核心里程碑目标 | 前置依赖 |
| --- | --- | --- | --- | --- |
| **13** | 终端核心体验、快捷键与全局命令面板 | P0 | 打磨高频终端渲染与交互，消除快捷键冲突与原生弹窗割裂 | 阶段 0～12 |
| **14** | 本地终端（ConPTY）与多后端会话抽象 | P0 | 从“SSH 客户端”升级为“本地 + 远程统一控制台” | 阶段 13 |
| **15** | SSH 进阶协议与连接资产升级 | P0/P1 | 支持 `-A` 转发、启动命令、`~/.ssh/config` 导入、共享凭据与树形分组 | 阶段 13（可与 14 并行） |
| **16** | SFTP 深度工作流与现代远程编辑器 | P1 | 补全暂停/续传、交互冲突确认、CWD 联动与代码级/外部编辑器 | 阶段 15 |
| **17** | 全维度监控、会话录制与批量运维增强 | P1 | 补全 CPU/磁盘/网络/进程监控、高亮/通知、实时广播与批量 `exec` | 阶段 14、15 |
| **18** | 桌面端高级窗口管理、国际化与扩展协议 | P2 | 完善多窗口/托盘流转、中英双语及串口/容器等扩展接入 | 阶段 14、16 |

## 4. 分阶段详细计划

### 4.1 阶段 13：终端核心体验、快捷键与全局命令面板（P0）

**目标**：在不改底层传输协议的前提下，优先提升日常终端渲染性能、输入习惯、键盘效率与界面一致性。

**功能范围**：

1. **xterm 渲染与交互升级**：
   - 接入 `@xterm/addon-webgl`（WebGL 上下文丢失或不支持时自动无感降级回默认 DOM/Canvas 渲染器）；
   - 接入 `@xterm/addon-web-links`（点击链接前二次确认并仅允许安全协议 `http:`/`https:`）与 `@xterm/addon-unicode11`；
   - 增加终端行为设置：选中自动复制、右键行为（上下文菜单 / 直接粘贴）、中键粘贴、`Ctrl+滚轮` 与 `Ctrl++`/`Ctrl+-`/`Ctrl+0` 快捷缩放字号；
   - 终端搜索栏新增正则表达式与整词匹配选项。
2. **终端主题库与环境色标**：
   - 扩展 `terminalThemes` 内置配色方案（Dark、Light、Tokyo Night、One Dark、Solarized、Dracula 等）并支持自定义调色板；
   - 连接配置支持可选环境标签与色标（如生产红、预发琥珀、测试蓝），在工作区标签与窗格标题栏清晰标识以防止误操作。
3. **全局命令面板（`Ctrl+K`）**：
   - 正式接入连接中心预留的 `Ctrl+K` / `⌘K` 快捷键；
   - 支持纯键盘模糊检索并触发：快速连接/打开已保存主机、切换工作区标签/窗格、执行快速命令、横向/纵向分屏、切换 SFTP/运维面板与导航视图。
4. **可配置快捷键与冲突治理**：
   - 将硬编码工作区快捷键迁移至设置配置（Settings Schema v3），支持界面可视化重映射与冲突检测；
   - 解决 `Ctrl+W` 拦截 Bash/Vim 向后删词的问题（默认改为 `Ctrl+Shift+W` 关闭窗格，并提供“终端按键优先”开关）。
5. **应用内统一确认框与文档同步**：
   - 使用符合 [`FRONTEND_DESIGN_PROMPT.md`](../design/FRONTEND_DESIGN_PROMPT.md) 视觉语言的应用内弹窗替换散落的 `window.confirm` / `window.prompt` / `window.alert`；
   - 同步更新 [`README.md`](../README.md) 的阶段状态说明。

**主要改动模块**：

- 前端：`package.json`、`src/domain/terminal/settings.ts`、`src/features/terminal/TerminalView.tsx`、`src/features/workspace/useWorkspaceShortcuts.ts`、新增 `src/features/command-palette/`、`src/components/ConfirmDialog.tsx`。
- 后端：`src-tauri/src/settings.rs`、`src-tauri/src/models.rs`（Settings Schema v2 → v3 迁移与参数校验）。

**安全与恢复约束**：

- 外链点击禁止直接拉起 `file:`、`javascript:`、`ms-msdt:` 等危险协议；
- 快捷键迁移保证旧版 `settings.json` 自动升级，无效快捷键自动回退默认绑定并给出提示。

**验收标准**：

- 连续输出 10 万行日志时终端滚动流畅、输入无明显卡顿；模拟 WebGL 上下文丢失可自动恢复渲染；
- 在远程 Bash 中按下 `Ctrl+W` 正常执行向后删词；
- `Ctrl+K` 打开命令面板后全程无需鼠标即可检索并启动连接；
- `settings.json` v2 → v3 往返与升级测试通过。

---

### 4.2 阶段 14：本地终端（ConPTY）与多后端会话抽象（P0）

**目标**：让 TerminalT 从单一 SSH 客户端升级为本地与远程统一的桌面控制台，本地 Shell 与 SSH 会话共享分屏、标签、主题和快捷键体系。

**功能范围**：

1. **统一会话后端抽象**：
   - 重构 `src-tauri/src/session.rs`，将 `SessionRegistry` 抽象为统一会话后端模型（`Ssh` | `LocalPty`），共用 `session-output`、`session-status`、输出批处理刷新、resize、手动重连及应用退出时的有界清理流程。
2. **Windows ConPTY 本地终端**：
   - 集成稳定 ConPTY 实现（如 `portable-pty` 或受控 Win32 ConPTY 封装）；
   - 自动探测可用本地环境：PowerShell 7（`pwsh.exe`）、Windows PowerShell（`powershell.exe`）、CMD、Git Bash 以及已安装的 WSL 发行版；
   - 支持本地终端 Profile 管理（名称、Shell 可执行路径、参数、初始工作目录、附加环境变量）与默认 Shell 设置；
   - 支持“一键新建本地标签”及与 SSH 会话在同一标签内混排分屏。
3. **生命周期与边界隔离**：
   - 对本地会话显式禁用不适用的 SFTP、远程监控与 SSH 隧道挂载，并给出清晰状态说明；
   - 关闭本地窗格或应用退出时可靠终止 ConPTY 及子进程树，防止后台孤儿进程残留。

**主要改动模块**：

- 后端：`src-tauri/Cargo.toml`、新增 `src-tauri/src/local_pty.rs`、`src-tauri/src/session.rs`、`src-tauri/src/models.rs`、`src-tauri/src/lib.rs`。
- 前端：`src/domain/session/types.ts`、`src/lib/ipc.ts`、`src/features/workspace/WorkspaceView.tsx`、`src/App.tsx`。

**安全与恢复约束**：

- 本地 Shell 路径与启动参数严格校验，不将本地环境变量中的敏感凭据写入诊断日志或工作区快照；
- 退出阶段对每个本地 PTY 实施有界等待与进程树强杀兜底，确保无阻塞退出。

**验收标准**：

- PowerShell、CMD、Git Bash、WSL 均支持中文 IME 输入、ANSI 256/TrueColor 渲染、`Ctrl+C` 中断与窗口 resize；
- 连续打开并关闭 50 个本地会话后，系统无遗留子进程与句柄泄漏；
- 同标签内“左本地 + 右 SSH”混合分屏输入输出严格隔离不串线。

---

### 4.3 阶段 15：SSH 进阶协议与连接资产升级（P0/P1）

**目标**：补齐高频 SSH 协议能力与团队/多主机资产管理效率，打通存量 `~/.ssh/config` 迁移路径。

**技术前置验证（Spike）**：

- 编码前先验证 `russh` 当前版本对 `agent_forward` 通道回调及 Windows OpenSSH Agent 命名管道转发的完整性与并发稳定性，再锁定后端与表单契约。

**功能范围**：

1. **SSH 协议进阶**：
   - **SSH Agent 转发（`-A`）**：按单连接显式启用（默认关闭，界面标注远端主机可借用本地 Agent 签名的安全风险），在 `VerifiedHandler` 中桥接 `auth-agent@openssh.com` 通道；
   - **启动命令与终端环境**：连接模型新增 `startupCommand`（会话就绪后自动注入执行）、自定义 `termType`（默认 `xterm-256color`）、`sendEnv` 环境变量列表与字符编码支持（UTF-8 / GBK / GB18030 流式转码）；
   - **SSH 密钥生成与公钥部署**：内置生成 `ed25519` / `rsa` 密钥对（可选口令保护）功能，并支持通过 SFTP 原子追加 `~/.ssh/authorized_keys`（自动确保 `.ssh` `0700` 与 `authorized_keys` `0600` 权限，禁止拼接 Shell 命令）；
   - **高级连接选项**：支持按单连接配置 SSH 压缩开关与兼容算法策略（全局默认保持安全强算法）。
2. **连接资产体系升级（Asset Schema v3 → v4）**：
   - **多级树形分组**：支持 `parentGroupId` 与循环引用校验、标签（Tags）、收藏置顶、连接拖拽移动分组与多选批量操作（批量连接/移动/删除）；
   - **共享凭据/身份模板（Identity）**：抽象独立凭据模板（用户名 + 认证方式 + Windows 凭据库引用），多台服务器可关联同一身份模板统一维护；
   - **`~/.ssh/config` 导入器**：解析常见指令（`Host`、`HostName`、`User`、`Port`、`IdentityFile`、`ProxyJump`、`ForwardAgent`、`LocalForward`、`RemoteForward`、`DynamicForward`），提供预览确认、冲突策略与不安全项告警后再写入资产库。

**主要改动模块**：

- 后端：`src-tauri/src/ssh_client.rs`、`src-tauri/src/authentication.rs`、`src-tauri/src/assets.rs`、`src-tauri/src/credentials.rs`、`src-tauri/src/models.rs`、新增 `src-tauri/src/ssh_config_import.rs`。
- 前端：`src/domain/connection/types.ts`、`src/features/connections/ConnectionDialog.tsx`、`src/App.tsx`、新增身份模板与密钥管理组件。

**安全与恢复约束**：

- 代理密码、共享身份密码/私钥口令全部存入 Windows 凭据库，导出的 JSON 默认不包含任何秘密；
- Agent 转发随会话断开立即关闭所有待处理签名通道，防止悬空句柄；
- `v3 → v4` 资产迁移支持自动备份与失败回滚，拒绝静默丢弃旧数据。

**验收标准**：

- loopback 集成测试验证开启 `-A` 后可通过跳板/远端完成 Agent 签名转发，断开会话即刻失效；
- 包含通配符、注释、多跳 `ProxyJump` 和端口转发的 `~/.ssh/config` 样例解析准确且无秘密泄漏；
- Schema v3 → v4 升级、导出导入往返测试全部通过。

---

### 4.4 阶段 16：SFTP 深度工作流与现代远程编辑器（P1）

**目标**：修复当前传输交互断点（`ask` 策略中止、无法暂停恢复），并将文件浏览与远程编辑提升到专业生产力水平。

**功能范围**：

1. **传输队列控制与交互式冲突处理**：
   - 支持单个/批量传输任务的**暂停与恢复**，实现同会话/同文件校验后的**断点续传**；
   - 补全 `TransferConflictPolicy::Ask` 闭环：后端在发现目标冲突时挂起当前文件并通过事件向前端发起确认请求，支持“覆盖 / 跳过 / 自动重命名 / 应用到本次任务其余文件”及取消超时清理；
   - 支持传输全局并发数与单任务带宽限速配置。
2. **SFTP 文件管理效率提升**：
   - 增加目录内即时过滤搜索、多列排序（名称/大小/修改时间/权限）与常用路径书签；
   - 支持**本地 + 远端双栏视图模式**与远端文件拖出下载；
   - 支持**跟随终端当前路径（Follow CWD）**（基于终端 OSC 7 目录序列解析，默认按开关可控）；
   - 补充创建软链接、修改属主 `chown`（服务端支持时）与路径快捷复制。
3. **现代远程编辑器与外部编辑器联动**：
   - 引入轻量级 **CodeMirror 6** 替换原生 `<textarea>`：支持语法高亮、行号、代码搜索替换、`Ctrl+S` 保存、大文件截断只读保护与换行符/编码指示；
   - 支持**本机外部编辑器打开**（如 VS Code）：受限下载至应用临时工作目录并监听保存事件，回传前执行远端版本冲突检测，原子写入后在关闭会话或应用退出时清理本地临时文件。

**主要改动模块**：

- 后端：`src-tauri/src/ssh_client.rs`、`src-tauri/src/transfer_registry.rs`、`src-tauri/src/models.rs`、新增 `src-tauri/src/remote_watch.rs`（外部编辑器文件监听）。
- 前端：`package.json`、`src/features/sftp/SftpPanel.tsx`、`src/domain/sftp/types.ts`、`src/domain/operations/types.ts`。

**安全与恢复约束**：

- 临时编辑目录禁止存放未加密敏感文件跨应用生命周期残留，退出时强制清理；
- 暂停或取消的断点临时文件（`.part`）在取消时彻底清理，续传前校验偏移与远端/本地修改状态；
- Follow CWD 解析的 OSC 7 路径作为不可信输入严格规范化，防止路径注入。

**验收标准**：

- 大文件传输中途暂停并恢复后，文件字节与 SHA-256 校验完全一致；
- `ask` 策略在多文件并发冲突场景下可正常交互响应、应用全部或安全取消；
- 外部编辑器保存文件时若远端已被他人修改，触发冲突提示且绝不静默覆盖。

---

### 4.5 阶段 17：全维度监控、会话录制与批量运维增强（P1）

**目标**：让运维人员在不切出控制台的情况下掌握主机全面状态、留存审计轨迹并安全高效地执行多机操作。

**功能范围**：

1. **全维度服务器监控**：
   - 将监控逻辑从 `ssh_client.rs` 拆分为独立 `src-tauri/src/metrics.rs`；
   - 扩展采集项：**CPU 总体及核心使用率**（基于前后两次 `/proc/stat` 差值计算）、**磁盘挂载点使用率与 I/O**、**网卡实时收发吞吐速率**、**主机系统信息**（发行版、内核、IP）；
   - 新增按需加载的**进程管理视图**（Top 进程筛选、带二次确认的信号终止）；
   - 补全 macOS / BSD 等非 Linux SSH 服务端降级采集兼容；
   - 前端提供轻量 SVG 实时趋势图表，面板关闭或会话不可用时立即停止轮询与远端采集。
2. **终端会话日志、录制回放与触发器**：
   - 支持按会话手动开启**实时输出日志保存**与**导出全部回滚缓冲**（顶部展示明显“正在记录”标识，默认关闭，与脱敏诊断日志物理隔离）；
   - 支持 **asciinema v2（`.cast`）格式录制与内置播放器回放**；
   - 支持自定义**终端关键字高亮规则**（正则 + 前/背景色）及**长耗时任务完成 / Bell 响铃系统通知**。
3. **批量运维工作流升级**：
   - 支持**分屏终端内实时键入同步广播**（勾选参与广播的窗格，顶部常驻醒目警示条，`Esc` 一键退出，避免误操作）；
   - 新增**非交互批量命令执行器**：通过独立 `exec` 通道并行向选中主机分发一次性脚本或命令，按主机汇总退出码、执行耗时与可折叠 stdout/stderr；
   - 快速命令完善分组 CRUD、导入导出与按主机/分组过滤。

**主要改动模块**：

- 后端：新增 `src-tauri/src/metrics.rs`、`src-tauri/src/session_log.rs`、`src-tauri/src/quick_commands.rs`、`src-tauri/src/lib.rs`。
- 前端：`src/features/operations/OperationsPanel.tsx`、`src/features/terminal/TerminalView.tsx`、`src/features/workspace/WorkspaceView.tsx`、`src/domain/operations/types.ts`。

**安全与恢复约束**：

- 会话日志/录制文件由用户显式指定开启与路径，严禁自动记录密码提示输入或写入应用诊断目录；
- 实时键盘广播默认关闭，切换标签/关闭窗格或失去焦点保护时可按策略自动解除或显式提示。

**验收标准**：

- 20 个并发连接开启监控时，平均每连接周期耗时受控且不阻塞交互式 PTY 输入；关闭面板后无后台采集残留；
- `.cast` 录制文件可在本应用内平滑回放且支持倍速/暂停；
- 20 台 loopback 会话同时执行批量 `exec` 能独立汇总各节点退出码与输出，断开的会话不会被计入成功。

---

### 4.6 阶段 18：桌面端高级窗口管理、国际化与扩展协议（P2）

**目标**：完善大型多任务桌面体验与双语支持，并按需接入串口、容器及硬件安全密钥能力。

**功能范围**：

1. **高级窗口与桌面集成**：
   - **单窗格临时最大化（Zoom Pane）** 与 **窗格拖拽互换位置**；
   - **多窗口管理**：支持将标签页分离为独立桌面窗口或合并回主窗口；
   - **系统托盘与全局热键**：最小化至托盘、托盘菜单快速启动常用连接/本地 Shell、可配置全局呼出热键（Quake 模式）与全屏专注模式。
2. **完整国际化（i18n）**：
   - 升级 `src/lib/i18n.ts`，支持简体中文与 English 实时切换，统一覆盖前端组件与后端错误码本地化映射。
3. **按需扩展协议与认证（可选子模块）**：
   - **串口控制台（Serial / COM）**：引入 `serialport` crate，接入统一 `SessionBackend`，支持串口枚举、波特率/数据位/停止位/校验位与流控配置；
   - **SSH 证书与 FIDO2/U2F 硬件密钥认证**；
   - **容器与环境快捷入口**：基于本地 ConPTY 探测并一键进入 Docker 容器或 Kubernetes Pod 终端。

**主要改动模块**：

- 后端：`src-tauri/src/lib.rs`、`src-tauri/tauri.conf.json`、`src-tauri/capabilities/`、`src-tauri/src/session.rs`、可选 `src-tauri/src/serial.rs`。
- 前端：`src/lib/i18n.ts`、`src/features/workspace/WorkspaceView.tsx`、`src/App.tsx`、串口连接配置面板。

**验收标准**：

- 多窗口与托盘常驻模式下执行应用退出或安装更新时，所有窗口、ConPTY、SSH、隧道与串口连接均能安全有界关闭；
- 中/英文切换后核心界面、弹窗及错误消息完整展示且无布局错位。

## 5. 跨阶段工程约束与验收标准

### 5.1 新增错误码域规划

沿用既有稳定错误码体系，新增功能按以下错误域定义（一经公开不得改变语义，技术详情必须脱敏）：

```text
SHORTCUT-*          快捷键冲突、保留键位或配置解析错误
LOCAL-PTY-*         ConPTY 启动失败、Shell 不可用、退出超时
AGENT-FORWARD-*     Agent 转发握手、通道拒绝或管道不可用
SSH-CONFIG-IMPORT-* ~/.ssh/config 解析、语法或安全策略告警
SFTP-CONFLICT-*     传输冲突交互超时、取消或拒绝
SFTP-WATCH-*        外部编辑器临时目录、同步冲突或回传失败
MONITOR-*           多平台指标采集、进程信号执行与超时错误
SESSION-LOG-*       会话日志/录制写入失败、权限或路径校验错误
SERIAL-*            串口占用、参数无效或热插拔断开
```

### 5.2 数据模型与 Schema 迁移约定

- **设置文档（`settings.json`）**：阶段 13 升级至 `schemaVersion: 3`（新增主题、快捷键映射、终端交互开关）；阶段 18 增加语言字段（兼容缺省默认 `zh-CN`）。
- **连接资产（`assets.json`）**：阶段 15 升级至 `schemaVersion: 4`（树形 `parentGroupId`、标签、环境色标、身份模板 `identities`、连接扩展选项 `startupCommand` / `forwardAgent` / `encoding`）。
- **本地工作区（`workspace.json`）**：阶段 14 支持 `localProfileId` 与 `backendType` 引用，保留旧版纯 SSH 布局向后兼容与单窗格回退策略。
- 每次 Schema 递增必须满足：旧版本自动无损升级、高版本导入显式拒绝并提示升级客户端、固定样例往返测试覆盖。

### 5.3 性能预算

在阶段 0～12 基线性能预算上追加：

- `Ctrl+K` 全局命令面板唤起与首屏过滤响应 ≤ 50 ms（1,000 条连接/命令规模下）；
- WebGL 渲染模式下 10 万行连续输出帧率稳定，不阻塞主线程 UI 点击与键入；
- 本地 ConPTY 会话首屏就绪时间 ≤ 300 ms（不含用户 PowerShell Profile 自身脚本耗时）；
- 20 台服务器开启全维度监控（5 秒周期）时，前端内存平稳、终端输入 P99 延迟增量 < 10 ms；
- SFTP 暂停/取消操作在 1 秒内终止远端/本地读写并释放文件句柄。

### 5.4 规范遵循与完成定义

每个阶段交付必须严格满足仓库规范：

1. **设计规范**：所有新增/重构前端页面、图表、弹窗与主题必须遵循 [`design/FRONTEND_DESIGN_PROMPT.md`](../design/FRONTEND_DESIGN_PROMPT.md) 及视觉基准；
2. **后端规范**：所有 Rust 新增或修改代码必须遵循 [`docs/rust-backend-development-guidelines.md`](./rust-backend-development-guidelines.md)；
3. **安全检查**：所有持久化文件、导出包、崩溃与诊断日志通过秘密扫描，无凭据泄漏；
4. **本地 CI 与版本同步**：含源码、测试或构建脚本修改的阶段完成时，同步递增 `0.1.0-N` 版本号（5 个版本/锁文件一致），并完整通过 `npm run release:version`、`npm run release:test` 与 `npm run release:audit`；
5. **文档与提交**：同步补充 `docs/development-stages/STAGE_N_*.md`、`docs/architecture/STAGE_N_*.md` 与 `docs/testing/STAGE_N_ACCEPTANCE.md`，只暂存当前需求相关文件并使用 Conventional Commits 提交。
