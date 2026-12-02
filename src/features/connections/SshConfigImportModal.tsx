import { useEffect, useMemo, useState } from 'react'
import { open } from '@tauri-apps/plugin-dialog'
import { Icon } from '../../components/Icon'
import {
  flattenGroupOptions,
  type ConnectionGroup,
  type SshConfigImportConflictPolicy,
  type SshConfigImportPreview,
  type SshConfigImportResult,
} from '../../domain/connection/types'
import { commitSshConfigImport, normalizeCommandError, previewSshConfigImport } from '../../lib/ipc'

interface SshConfigImportModalProps {
  open: boolean
  groups: ConnectionGroup[]
  defaultGroupId: string
  onClose: () => void
  onImported: () => Promise<void>
}

export function SshConfigImportModal({ open: visible, groups, defaultGroupId, onClose, onImported }: SshConfigImportModalProps) {
  const [sourcePath, setSourcePath] = useState<string>()
  const [preview, setPreview] = useState<SshConfigImportPreview>()
  const [selectedAliases, setSelectedAliases] = useState<Set<string>>(new Set())
  const [targetGroupId, setTargetGroupId] = useState(defaultGroupId)
  const [conflictPolicy, setConflictPolicy] = useState<SshConfigImportConflictPolicy>('skip')
  const [allowRiskyForwardAgent, setAllowRiskyForwardAgent] = useState(false)
  const [allowNonLoopbackTunnels, setAllowNonLoopbackTunnels] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string>()
  const [result, setResult] = useState<SshConfigImportResult>()

  const groupOptions = useMemo(() => flattenGroupOptions(groups), [groups])

  useEffect(() => {
    if (!visible) {
      setPreview(undefined)
      setSelectedAliases(new Set())
      setError(undefined)
      setResult(undefined)
      setAllowRiskyForwardAgent(false)
      setAllowNonLoopbackTunnels(false)
      return
    }
    setTargetGroupId(defaultGroupId)
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !busy) onClose()
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [busy, defaultGroupId, onClose, visible])

  if (!visible) return null

  const loadPreview = async (explicitPath?: string) => {
    setError(undefined)
    setResult(undefined)
    setBusy(true)
    try {
      const data = await previewSshConfigImport(explicitPath)
      setSourcePath(explicitPath)
      setPreview(data)
      setSelectedAliases(new Set(data.entries.map((entry) => entry.alias)))
      setAllowRiskyForwardAgent(false)
      setAllowNonLoopbackTunnels(false)
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setBusy(false)
    }
  }

  const chooseCustomFile = async () => {
    const selected = await open({ multiple: false, directory: false, title: '选择 OpenSSH Config 文件' })
    if (typeof selected === 'string') {
      await loadPreview(selected)
    }
  }

  const selectedEntries = (preview?.entries ?? []).filter((entry) => selectedAliases.has(entry.alias))
  const hasForwardAgentRisk = selectedEntries.some((entry) => entry.forwardAgent)
  const hasNonLoopbackTunnelRisk = selectedEntries.some((entry) => entry.tunnels.some((tunnel) => tunnel.nonLoopback))

  const toggleAlias = (alias: string) => {
    setSelectedAliases((current) => {
      const next = new Set(current)
      if (next.has(alias)) next.delete(alias)
      else next.add(alias)
      return next
    })
  }

  const handleCommit = async () => {
    if (!preview || selectedEntries.length === 0) return
    setError(undefined)
    setBusy(true)
    try {
      const summary = await commitSshConfigImport({
        sourcePath,
        selectedAliases: [...selectedAliases],
        targetGroupId,
        conflictPolicy,
        allowRiskyForwardAgent,
        allowNonLoopbackTunnels,
      })
      setResult(summary)
      await onImported()
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="dialog-backdrop" role="presentation">
      <section className="connection-dialog stage15-modal" role="dialog" aria-modal="true" aria-labelledby="ssh-config-import-title">
        <header className="dialog-header">
          <div>
            <span className="eyebrow">OPENSSH CONFIG IMPORTER</span>
            <h2 id="ssh-config-import-title">导入 ~/.ssh/config</h2>
            <p>仅在您显式触发时解析配置文件并预览跳板链、端口转发与安全风险，确认后再写入资产库。</p>
          </div>
          <button className="dialog-close" type="button" onClick={onClose} disabled={busy} aria-label="关闭"><Icon name="close" /></button>
        </header>

        <div className="connection-form">
          <div className="inline-actions-row">
            <button className="primary-button" type="button" onClick={() => void loadPreview(undefined)} disabled={busy}>
              读取默认 ~/.ssh/config
            </button>
            <button className="secondary-button" type="button" onClick={() => void chooseCustomFile()} disabled={busy}>
              <Icon name="folder" />选择其他配置文件…
            </button>
            {preview && <span className="muted-path">{preview.sourcePath}</span>}
          </div>

          {preview && (
            <>
              {preview.warnings.length > 0 && (
                <div className="import-warnings" role="status">
                  <strong>解析与安全提示 ({preview.warnings.length})</strong>
                  <ul>
                    {preview.warnings.slice(0, 8).map((warning, index) => (
                      <li key={`${warning.code}-${warning.line}-${index}`}>
                        <span className="warning-code">{warning.code}</span> {warning.message}
                      </li>
                    ))}
                  </ul>
                </div>
              )}

              <div className="import-toolbar">
                <span>已解析 {preview.entries.length} 个主机，已选 {selectedEntries.length} 个</span>
                <div className="inline-actions-row">
                  <button className="secondary-button compact-btn" type="button" onClick={() => setSelectedAliases(new Set(preview.entries.map((entry) => entry.alias)))}>全选</button>
                  <button className="secondary-button compact-btn" type="button" onClick={() => setSelectedAliases(new Set())}>全不选</button>
                </div>
              </div>

              <div className="import-entry-list">
                {preview.entries.length === 0 ? (
                  <p className="muted-hint">未解析出可导入的具体 Host 别名（通配符块已作为继承规则处理）。</p>
                ) : (
                  preview.entries.map((entry) => (
                    <label key={entry.alias} className="import-entry-row">
                      <input type="checkbox" checked={selectedAliases.has(entry.alias)} onChange={() => toggleAlias(entry.alias)} />
                      <div>
                        <strong>
                          {entry.alias}
                          {entry.conflictsWithConnectionId && <span className="import-badge warn">同名冲突</span>}
                          {entry.forwardAgent && <span className="import-badge danger">-A 转发</span>}
                          {entry.jumpHostAliases.length > 0 && <span className="import-badge">跳板: {entry.jumpHostAliases.join('→')}</span>}
                          {entry.tunnels.length > 0 && <span className="import-badge">{entry.tunnels.length} 条隧道</span>}
                        </strong>
                        <span>{entry.username}@{entry.host}:{entry.port}{entry.privateKeyPath ? ` · ${entry.privateKeyPath}${entry.identityFileMissing ? ' (文件缺失)' : ''}` : ''}</span>
                      </div>
                    </label>
                  ))
                )}
              </div>

              <div className="form-grid">
                <label className="form-field">
                  <span>导入目标分组</span>
                  <select value={targetGroupId} onChange={(event) => setTargetGroupId(event.target.value)}>
                    {groupOptions.map((option) => (
                      <option key={option.id} value={option.id}>{option.label}</option>
                    ))}
                  </select>
                </label>
                <label className="form-field">
                  <span>同名连接冲突策略</span>
                  <select value={conflictPolicy} onChange={(event) => setConflictPolicy(event.target.value as SshConfigImportConflictPolicy)}>
                    <option value="skip">跳过已有连接</option>
                    <option value="overwrite">覆盖已有连接</option>
                    <option value="rename">自动重命名保留双方</option>
                  </select>
                </label>
              </div>

              {hasForwardAgentRisk && (
                <label className="remember-row risk-confirm-row">
                  <input type="checkbox" checked={allowRiskyForwardAgent} onChange={(event) => setAllowRiskyForwardAgent(event.target.checked)} />
                  <span>我已知晓 ForwardAgent (-A) 会允许远端服务器借用本地 SSH Agent 签名，确认导入</span>
                </label>
              )}
              {hasNonLoopbackTunnelRisk && (
                <label className="remember-row risk-confirm-row">
                  <input type="checkbox" checked={allowNonLoopbackTunnels} onChange={(event) => setAllowNonLoopbackTunnels(event.target.checked)} />
                  <span>我已知晓所选配置包含远程转发 (-R) 或非本机监听隧道，确认导入规则</span>
                </label>
              )}
            </>
          )}

          {result && (
            <div className="test-success" role="status">
              <Icon name="shield" />
              导入完成：新增 {result.importedConnections} 个、覆盖 {result.overwrittenConnections} 个、跳过 {result.skippedConnections} 个连接，新增 {result.importedTunnels} 条隧道。
            </div>
          )}
        </div>

        {error && <div className="connection-error" role="alert"><strong>{error}</strong></div>}

        <footer className="dialog-actions">
          <button className="secondary-button" type="button" onClick={onClose} disabled={busy}>关闭</button>
          <button
            className="primary-button"
            type="button"
            onClick={() => void handleCommit()}
            disabled={busy || !preview || selectedEntries.length === 0 || (hasForwardAgentRisk && !allowRiskyForwardAgent) || (hasNonLoopbackTunnelRisk && !allowNonLoopbackTunnels)}
          >
            {busy ? '正在导入…' : `确认导入 (${selectedEntries.length})`}
          </button>
        </footer>
      </section>
    </div>
  )
}
