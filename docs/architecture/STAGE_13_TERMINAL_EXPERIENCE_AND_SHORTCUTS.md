# 阶段 13 架构：终端核心体验、快捷键与全局命令面板

## 设置模型与 Schema v3 迁移

- `AppSettings` 升级至 `schemaVersion: 3`，新增 `copyOnSelect`、`rightClickAction`（`menu | paste`）、`middleClickPaste`、`customTheme`、`terminalPriorityShortcuts` 与 `shortcuts`（9 项工作区快捷键）。
- `SettingsStore::load` 对 `schemaVersion` 1 与 2 分别保留 `.json.v1.bak` / `.json.v2.bak` 原始备份后原子迁移至 v3；高版本仍保持只读拒绝。
- Rust 后端与前端共享一致的快捷键规范化与校验逻辑：必须包含 `Ctrl` 或 `Alt` 修饰键，拒绝 `Ctrl+C` / `Ctrl+D` / `Ctrl+Z` / `Ctrl+W` / `Ctrl+L` / `Ctrl+R` 等终端控制键（`SHORTCUT-RESERVED-KEY`），拒绝重复键位（`SHORTCUT-CONFLICT`）。

## 终端渲染、缩放与外链安全边界

- `TerminalView` 加载 `@xterm/addon-unicode11`、`@xterm/addon-web-links` 与 `@xterm/addon-webgl`；WebGL 初始化失败或触发 `onContextLoss` 时自动释放并回退至默认渲染器。
- 点击外链前先验证协议仅限 `http:` / `https:` 并通过应用内 `ConfirmDialog` 二次确认；后端 `open_external_url` 二次校验长度、控制字符与危险字符后，在 Windows 下直接调用 `ShellExecuteW("open", ...)`，不经过命令行 Shell。
- 粘贴操作（快捷键、右键直接粘贴、中键粘贴）统一经过多行或超 1,000 字符安全粘贴确认。

## 连接环境标识与前端弹窗统一

- `ConnectionProfile` 与 `SaveConnectionRequest` 新增可选 `environmentTag`（`prod | staging | dev | test`），保持 `assets.json` schema v3 向后兼容，并在复制与导入导出中保留。
- `DialogProvider`（`src/components/ConfirmDialog.tsx`）提供无障碍、可键盘关闭的 `confirm` / `confirmWithExtra` / `prompt` / `alert` 服务，危险操作默认焦点落在取消按钮。
