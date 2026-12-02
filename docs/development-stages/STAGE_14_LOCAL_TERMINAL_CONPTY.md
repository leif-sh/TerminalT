# 阶段 14：本地终端（ConPTY）与多后端会话抽象

## 1. 阶段目标

将 TerminalT 从单一 SSH 客户端升级为本地与远程统一的桌面控制台。本地 Shell 与 SSH 会话共享工作区标签、横向/纵向分屏、xterm 终端渲染、主题、快捷键与全局命令面板体系，同时严格隔离仅适用于远程 SSH 的功能边界。

## 2. 范围

- **统一会话后端抽象**：重构 `SessionRegistry`，以 `SessionBackend` 统一管理 `Mock`、`Ssh` 与 `LocalPty`，共用 `write_session`、`resize_session`、`close_session`、`close_all_bounded` 以及 `session-output` / `session-status` 事件流；
- **Windows ConPTY 本地终端**：基于系统 Win32 ConPTY（`CreatePseudoConsole`、`ResizePseudoConsole`、`ClosePseudoConsole`）与 Job Object（`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` + `TerminateJobObject`）实现受控本地终端，支持中文 UTF-8 输入输出、`Ctrl+C` 中断、窗口 resize 与进程树有界退出；
- **本地 Shell 自动探测与配置管理**：自动探测 PowerShell 7（`pwsh.exe`）、Windows PowerShell（`powershell.exe`）、CMD（`cmd.exe`）、Git Bash 及已安装的 WSL 发行版；支持保存自定义本地终端配置（名称、Shell 类型、可执行路径、启动参数、初始工作目录、附加环境变量）与默认 Shell 设置；
- **混排工作区与命令面板集成**：支持一键打开默认本地终端、从空窗格/空工作区/侧栏快捷芯片/命令面板（`Ctrl+K`）启动本地终端，支持同标签内“左本地 + 右 SSH”混排分屏，并将 `workspace.json` 升级至 Schema v2 以持久化本地与远程混合布局入口；
- **功能边界隔离**：本地会话禁用 SFTP 文件面板、远程服务器监控、批量文件分发与 SSH 隧道挂载，后端统一返回 `LOCAL-PTY-UNSUPPORTED`，前端显式提示并阻止误调用。

## 3. 验收标准

- PowerShell、CMD、Git Bash、WSL 探测与启动链路通过校验与集成测试，中文输出、`Ctrl+C` 中断与 `ResizePseudoConsole` 正常工作；
- 连续创建并关闭 50 个 ConPTY 本地会话后无残留子进程与句柄泄漏；
- 并发本地会话之间输入输出严格隔离；
- 本地会话调用 SFTP、远程监控、传输或隧道命令稳定返回 `LOCAL-PTY-UNSUPPORTED`；
- `workspace.json` v1 自动备份并无损迁移到 v2；全部 lint、前端测试、构建、Clippy、Rust 测试与安全审计通过。
