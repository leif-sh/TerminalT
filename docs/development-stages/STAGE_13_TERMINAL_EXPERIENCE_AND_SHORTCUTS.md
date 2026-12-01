# 阶段 13：终端核心体验、快捷键与全局命令面板

## 1. 阶段目标

在不改变底层 SSH/SFTP 传输协议的前提下，提升日常终端渲染性能、鼠标与键盘交互体验、主题与环境辨识度、全局键盘检索效率，并消除工作区快捷键与远端 Shell 的按键冲突以及浏览器原生弹窗割裂。

## 2. 范围

- 终端模拟器升级：接入 WebGL 渲染（上下文丢失自动降级）、Unicode 11 宽字符支持、安全外部链接点击确认与系统浏览器打开；
- 终端高频交互：选中即复制、右键菜单/直接粘贴切换、中键点击粘贴、`Ctrl+滚轮` 与 `Ctrl++`/`Ctrl+-`/`Ctrl+0` 单窗格临时缩放；
- 终端搜索增强：区分大小写、整词匹配与正则表达式匹配（含非法正则容错）；
- 主题与环境标识：6 套内置主题（Dark、Light、Tokyo Night、One Dark、Solarized Dark、Dracula）及自定义背景/前景/光标调色板；连接支持 `prod`/`staging`/`dev`/`test` 环境标识；
- 全局命令面板（默认 `Ctrl+K`）：模糊搜索并触发活动标签切换、已保存连接、快速命令与工作区操作；
- 可配置快捷键与冲突保护：Settings Schema v3，支持界面录入与验证（`SHORTCUT-INVALID`、`SHORTCUT-RESERVED-KEY`、`SHORTCUT-CONFLICT`），默认将关闭窗格调整为 `Ctrl+Shift+W` 以避让 Bash/Vim `Ctrl+W`；
- 应用内统一对话框：使用 `DialogProvider` 替换全量浏览器原生 `window.confirm` / `window.prompt` / `window.alert`。

## 3. 验收标准

- `settings.json` v1/v2 可自动备份并无损迁移到 v3；高版本 schema 明确拒绝且不覆盖原文件；
- 外部链接严格校验仅允许 `http://` 和 `https://`，Windows 下通过 `ShellExecuteW` 打开；
- 全部单元测试、类型检查、构建、Clippy、Rust 测试与安全审计通过。
