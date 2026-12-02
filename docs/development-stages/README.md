# TerminalT 阶段开发文档

本目录将 TerminalT 基础版与后续演进范围拆分为可独立计划、开发和验收的阶段。阶段 0～6 是已完成的基础版，阶段 7～12 来自《[TerminalT 总体开发文档](../TERMINALT_OVERALL_DEVELOPMENT_PLAN.md)》，阶段 13～18 来自《[TerminalT 控制台工具演进开发计划](../CONSOLE_TOOL_EVOLUTION_PLAN.md)》（各阶段启动编码前需补充对应的 `STAGE_N_*.md` 细化文档）。开发应按依赖推进；允许并行的阶段仍需满足各文档列出的前置条件和接口约束。

## 阶段总览

| 阶段 | 文档 | 阶段成果 | 建议里程碑 |
| --- | --- | --- | --- |
| 0 | [工程基础与架构骨架](./STAGE_0_FOUNDATION.md) | 可扩展的 Tauri、React、Rust 工程骨架 | 工程基线 |
| 1 | [SSH 单会话最小闭环](./STAGE_1_SSH_MVP.md) | 能通过密码或私钥进入远程 Shell | 内部 Alpha |
| 2 | [连接资产与安全凭据](./STAGE_2_CONNECTIONS_AND_CREDENTIALS.md) | 可安全保存、组织和复用连接 | Alpha 完整版 |
| 3 | [多会话与完整终端体验](./STAGE_3_TERMINAL_EXPERIENCE.md) | 满足日常使用的多标签终端 | 功能 Beta |
| 4 | [基础 SFTP 文件能力](./STAGE_4_SFTP.md) | SSH 与基础文件传输闭环 | 功能完整 Beta |
| 5 | [设置、数据迁移与诊断](./STAGE_5_SETTINGS_AND_DIAGNOSTICS.md) | 配置、备份和问题诊断能力完整 | RC |
| 6 | [稳定性、安全与发布](./STAGE_6_RELEASE.md) | 达到 Windows 基础版发布标准 | v1.0 |
| 7 | [认证兼容性](./STAGE_7_AUTHENTICATION_COMPATIBILITY.md) | 支持交互认证、2FA、每次询问和 SSH Agent | 专业连接 Beta |
| 8 | [网络路径与 SSH 隧道](./STAGE_8_NETWORK_PATHS_AND_TUNNELS.md) | 支持代理、多跳和 `-L/-R/-D` | 专业连接 Beta |
| 9 | [SFTP 完整工作流](./STAGE_9_COMPLETE_SFTP_WORKFLOW.md) | 支持目录、批量、权限和可靠传输队列 | 文件工作流 Beta |
| 10 | [安全更新与发布](./STAGE_10_SECURE_UPDATES_AND_RELEASE.md) | 建立签名更新、失败恢复和发布链路 | 安全发布 RC |
| 11 | [终端工作区效率](./STAGE_11_TERMINAL_WORKSPACE.md) | 支持分屏、布局、标签增强和自动重连 | 工作区 RC |
| 12 | [运维生产力](./STAGE_12_OPERATIONS_PRODUCTIVITY.md) | 支持快速命令、并发会话、监控和远程编辑 | 核心替代版 |
| 13 | [终端核心体验、快捷键与全局命令面板](./STAGE_13_TERMINAL_EXPERIENCE_AND_SHORTCUTS.md) | WebGL/WebLinks/正则搜索、主题与环境色标、`Ctrl+K` 命令面板、可配置快捷键 | 控制台体验基线 |
| 14 | [本地终端（ConPTY）与多后端会话抽象](./STAGE_14_LOCAL_TERMINAL_CONPTY.md) | 抽象 `SessionBackend`、PowerShell/CMD/Git Bash/WSL 本地终端与混合分屏 | 统一控制台 Beta |
| 15 | [SSH 进阶协议与连接资产升级](./STAGE_15_SSH_ADVANCED_AND_ASSETS.md) | Agent 转发、启动命令、编码支持、密钥管理、`~/.ssh/config` 导入、树形分组与共享凭据 | 专业运维 Beta |
| 16 | [SFTP 深度工作流与现代远程编辑器](../CONSOLE_TOOL_EVOLUTION_PLAN.md#44-阶段-16sftp-深度工作流与现代远程编辑器p1) | 传输暂停/续传、交互式冲突确认、双栏/Follow CWD、CodeMirror 6 与外部编辑器联动 | 文件与编辑 RC |
| 17 | [全维度监控、会话录制与批量运维增强](../CONSOLE_TOOL_EVOLUTION_PLAN.md#45-阶段-17全维度监控会话录制与批量运维增强p1) | CPU/磁盘/网络/进程监控、会话日志与 `.cast` 录制、高亮提醒、实时广播与批量 `exec` | 运维生产力 RC |
| 18 | [桌面端高级窗口管理、国际化与扩展协议](../CONSOLE_TOOL_EVOLUTION_PLAN.md#46-阶段-18桌面端高级窗口管理国际化与扩展协议p2) | Zoom Pane、多窗口/托盘/Quake 热键、中英 i18n、串口/FIDO2/容器扩展 | 完整桌面控制台 |

## 执行规则

1. 每个阶段开始前，确认上一阶段的退出条件已经满足。
2. 功能开发必须同时完成对应的异常路径、资源释放和测试，不把这些工作推迟到后续发布阶段。
3. 阶段 6 是基础版系统级加固；阶段 10 是后续签名更新与发布能力，两者都不替代各功能阶段自身验收。
4. 未列入总体开发文档的能力不得顺带实现；新增范围必须先更新总体文档和对应阶段文档。
5. 前端、Rust 后端和测试任务应围绕同一个稳定数据模型与错误码契约开发。
6. 阶段 7 启动前必须恢复 `AGENTS.md` 引用但当前缺失的前端、Rust 和提交前 CI 规范。

## 功能归属速查

| 功能域 | 主要阶段 | 补充阶段 |
| --- | --- | --- |
| 工程架构、IPC、国际化、基础日志 | 0 | 5、6 |
| SSH 握手、认证、主机密钥、PTY Shell | 1 | 6 |
| 连接列表、分组、搜索、快速连接 | 2 | 5 |
| 凭据库、连接与主机密钥持久化 | 2 | 6 |
| 多标签、终端交互、显示设置、重连 | 3 | 6 |
| SFTP 浏览、文件操作、传输队列 | 4 | 6 |
| 通用设置、导入导出、诊断日志 | 5 | 6 |
| 性能、稳定性、安全审计、安装发布 | 6 | — |
| 交互认证、2FA、每次询问、SSH Agent | 7 | 8 |
| HTTP/SOCKS5 代理、Jump Host、多跳 | 8 | 7 |
| 本地、远程、动态端口转发 | 8 | 10 |
| SFTP 目录递归、批量、权限管理 | 9 | 12 |
| 签名更新、版本通道和发布自动化 | 10 | 7～9 |
| 分屏、布局恢复、标签增强、自动重连 | 11 | 8 |
| 快速命令、并发会话、广播输入 | 12 | 11 |
| 服务器监控和远程文本编辑 | 12 | 9 |
| 终端渲染增强、主题库、命令面板与可配置快捷键 | 13 | 18 |
| 本地终端（ConPTY）、Shell 探测与多后端抽象 | 14 | 18 |
| Agent 转发、启动命令、密钥管理、`~/.ssh/config` 导入 | 15 | — |
| 树形分组、标签收藏与共享凭据模板 | 15 | — |
| SFTP 暂停续传、交互冲突确认、双栏与 Follow CWD | 16 | — |
| 现代代码编辑器与本机外部编辑器联动 | 16 | — |
| CPU/磁盘/网络/进程监控、会话日志、`.cast` 录制与批量 `exec` | 17 | — |
| 多窗口、系统托盘、全局热键、i18n 与串口/容器扩展 | 18 | 14 |

## 阶段状态建议

每个阶段可使用以下状态管理：

- `未开始`：前置条件未满足或尚未排期；
- `开发中`：功能与自动化测试正在实现；
- `联调中`：前后端契约稳定，正在进行真实服务器验证；
- `验收中`：功能冻结，只修复本阶段缺陷；
- `已完成`：退出条件全部满足且无阻断级、严重级缺陷。
