# TerminalT 安全发布手册

## 首次配置

1. 在隔离的受控环境运行 `npm run tauri signer generate -- -w <protected-path>`。
2. 将私钥和口令保存到 protected secrets：`TAURI_SIGNING_PRIVATE_KEY`、`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。
3. 将双人复核的公钥全文保存为 Actions variable `TAURI_UPDATER_PUBLIC_KEY`。
4. 私钥至少保留一份离线加密备份；不得复制到仓库、`.env`、普通开发机配置或构建日志。

Tauri updater 的签名要求和 Windows 安装行为以[官方 updater 文档](https://v2.tauri.app/plugin/updater/)为准。

## 发布步骤

1. 确认五处版本均为 `MAJOR.MINOR.PATCH-N`，并创建对应签名标签 `vMAJOR.MINOR.PATCH-N`。
2. 手动运行 `Release candidate`，输入现有签名标签；首次不勾选发布。工作流会创建包含全部产物的 draft Release。
3. 工作流执行测试、构建、Clippy 和安全审计，生成 NSIS、`.sig`、校验和、`latest.json` 与 provenance。
4. 直接从 draft Release 复核 provenance、提交、工具版本、产物名、SHA-256 和签名。
5. 用 draft 中的同一组产物执行阶段 10 Windows 验收；通过后以同一标签重新运行并勾选发布。该模式只解除现有 draft，不替换已验收资产。
6. 下载公开 Release 中的 `latest.json`，确认 URL、版本、签名和 SHA-256 与候选一致。

## 回滚

- 客户端不接受降级。发现问题时撤下 `latest.json` 或资产，阻止新的检查命中。
- 已更新客户端通过更高版本号的修复版本前滚；不要复用旧版本号或旧签名。
- 安装失败的客户端继续运行原版本；迁移失败时保留原文件和备份。
- 必须降级时使用人工完整安装流程并先备份数据，自动 updater 不承诺降级兼容。
