# 阶段 13 验收记录

## 自动化覆盖

- 前端快捷键领域逻辑（`src/domain/terminal/shortcuts.test.ts`）：规范化修饰键、事件匹配、无效格式/保留 Shell 键位/冲突校验、冲突配置安全回退；
- 设置规范化与主题解析（`src/domain/terminal/settings.test.ts`）：v2 设置升级、自定义十六进制颜色过滤与主题解析；
- 连接环境标识（`src/domain/connection/types.test.ts`、`src-tauri/src/assets.rs`）：合法/非法 `environmentTag` 校验、复制与导入导出往返；
- 命令面板搜索（`src/features/command-palette/search.test.ts`）：精确/前缀/子串/模糊子序列评分排序；
- Rust 设置迁移与外链校验（`src-tauri/src/settings.rs`、`src-tauri/src/lib.rs`）：v1→v3 与 v2→v3 备份迁移、未来版本拒绝、`SHORTCUT-*` 错误码触发、`http/https` 与危险协议拦截。

## 安全与交互检查

- 全局检索 `src/` 确认无残留 `window.confirm` / `window.prompt` / `window.alert` 原生浏览器弹窗；
- 危险确认对话框默认焦点位于“取消”按钮，支持 `Escape` 关闭与焦点恢复；
- `open_external_url` 仅接受 `http://` / `https://` 且不经过 `cmd` / `powershell` 执行。
