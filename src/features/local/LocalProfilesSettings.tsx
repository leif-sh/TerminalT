import { useState, type FormEvent } from 'react'
import { open } from '@tauri-apps/plugin-dialog'
import { Icon } from '../../components/Icon'
import { useDialog } from '../../components/dialogContext'
import {
  formatShellKindBadge,
  formatShellKindLabel,
  validateLocalProfileDraft,
  type DetectedLocalShell,
  type LocalEnvEntry,
  type LocalProfileSnapshot,
  type LocalShellKind,
  type LocalTerminalProfile,
  type SaveLocalProfileRequest,
} from '../../domain/local/types'
import {
  deleteLocalProfile,
  normalizeCommandError,
  saveLocalProfile,
  setDefaultLocalProfile,
} from '../../lib/ipc'

interface LocalProfilesSettingsProps {
  detectedShells: DetectedLocalShell[]
  snapshot: LocalProfileSnapshot
  onRefreshShells: () => Promise<void>
  onSnapshotChanged: (snapshot: LocalProfileSnapshot) => void
  onOpenLocalSession: (profileId?: string, title?: string) => void
}

interface ProfileEditorState {
  id?: string
  name: string
  shellKind: LocalShellKind
  executable: string
  argsText: string
  workingDirectory: string
  env: LocalEnvEntry[]
}

const emptyEditor = (): ProfileEditorState => ({
  name: '',
  shellKind: 'custom',
  executable: '',
  argsText: '',
  workingDirectory: '',
  env: [],
})

function editorFromProfile(profile: LocalTerminalProfile): ProfileEditorState {
  return {
    id: profile.id,
    name: profile.name,
    shellKind: profile.shellKind,
    executable: profile.executable,
    argsText: profile.args.join(' '),
    workingDirectory: profile.workingDirectory ?? '',
    env: profile.env.map((item) => ({ ...item })),
  }
}

export function LocalProfilesSettings({
  detectedShells,
  snapshot,
  onRefreshShells,
  onSnapshotChanged,
  onOpenLocalSession,
}: LocalProfilesSettingsProps) {
  const dialog = useDialog()
  const [editor, setEditor] = useState<ProfileEditorState>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string>()
  const [notice, setNotice] = useState<string>()

  const refreshAll = async (nextNotice?: string) => {
    await onRefreshShells()
    if (nextNotice) setNotice(nextNotice)
    setError(undefined)
  }

  const handleSetDefault = async (profileId?: string) => {
    setBusy(true)
    try {
      const updated = await setDefaultLocalProfile(profileId)
      onSnapshotChanged(updated)
      setNotice(profileId ? '已更新默认本地终端配置' : '已恢复自动选择默认本地 Shell')
      setError(undefined)
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setBusy(false)
    }
  }

  const handleSave = async (event: FormEvent) => {
    event.preventDefault()
    if (!editor) return
    const request: SaveLocalProfileRequest = {
      id: editor.id,
      name: editor.name.trim(),
      shellKind: editor.shellKind,
      executable: editor.executable.trim(),
      args: splitArgs(editor.argsText),
      workingDirectory: editor.workingDirectory.trim() || undefined,
      env: editor.env
        .map((entry) => ({ key: entry.key.trim(), value: entry.value }))
        .filter((entry) => entry.key.length > 0 || entry.value.length > 0),
    }
    const validation = validateLocalProfileDraft(request)
    if (validation) {
      setError(validation)
      return
    }
    setBusy(true)
    try {
      const saved = await saveLocalProfile(request)
      const nextProfiles = [...snapshot.profiles.filter((item) => item.id !== saved.id), saved]
      onSnapshotChanged({ ...snapshot, profiles: nextProfiles })
      setEditor(undefined)
      setNotice(`已保存本地终端配置“${saved.name}”`)
      setError(undefined)
    } catch (cause) {
      const commandError = normalizeCommandError(cause)
      setError(`${commandError.message} (${commandError.code})`)
    } finally {
      setBusy(false)
    }
  }

  const handleDelete = async (profile: LocalTerminalProfile) => {
    const confirmed = await dialog.confirm({
      title: `删除本地终端配置“${profile.name}”`,
      message: '已打开的本地终端窗口不会关闭；若该配置为默认 Shell，将回退到自动选择。',
      confirmLabel: '确认删除',
      danger: true,
    })
    if (!confirmed) return
    setBusy(true)
    try {
      await deleteLocalProfile(profile.id)
      onSnapshotChanged({
        ...snapshot,
        defaultProfileId: snapshot.defaultProfileId === profile.id ? undefined : snapshot.defaultProfileId,
        profiles: snapshot.profiles.filter((item) => item.id !== profile.id),
      })
      setNotice(`已删除本地终端配置“${profile.name}”`)
      setError(undefined)
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setBusy(false)
    }
  }

  const pickExecutable = async () => {
    if (!editor) return
    const selected = await open({ multiple: false, directory: false })
    if (typeof selected === 'string' && selected) {
      setEditor({ ...editor, executable: selected })
    }
  }

  const pickWorkingDir = async () => {
    if (!editor) return
    const selected = await open({
      multiple: false,
      directory: true,
      defaultPath: editor.workingDirectory || undefined,
    })
    if (typeof selected === 'string' && selected) {
      setEditor({ ...editor, workingDirectory: selected })
    }
  }

  return (
    <>
      <header>
        <span className="eyebrow">LOCAL CONPTY</span>
        <h2>本地终端与 Shell 配置</h2>
        <p>自动探测本机 PowerShell、CMD、Git Bash 与 WSL，并支持自定义启动参数、工作目录与环境变量。</p>
      </header>

      {error && <div className="settings-error" role="alert">{error}</div>}
      {notice && <div className="settings-message" role="status">{notice}</div>}

      <div className="local-section-header">
        <div>
          <strong>已探测的本机环境</strong>
          <span>默认策略：{snapshot.defaultProfileId ? '已指定默认配置' : '自动优先 PowerShell 7 / Windows PowerShell'}</span>
        </div>
        <div className="local-section-actions">
          {snapshot.defaultProfileId && (
            <button type="button" className="secondary-button" disabled={busy} onClick={() => void handleSetDefault(undefined)}>
              恢复自动默认
            </button>
          )}
          <button type="button" className="secondary-button" disabled={busy} onClick={() => void refreshAll('已重新探测本地 Shell 环境')}>
            重新探测
          </button>
        </div>
      </div>

      <div className="settings-card local-shell-list">
        {detectedShells.length === 0 ? (
          <div className="local-empty-note">当前平台未探测到可用本地 Shell。</div>
        ) : (
          detectedShells.map((shell) => {
            const isDefault = snapshot.defaultProfileId === shell.id
            return (
              <div className="setting-row local-shell-row" key={shell.id}>
                <span className="local-kind-badge">{formatShellKindBadge(shell.shellKind)}</span>
                <div className="local-shell-meta">
                  <strong>
                    {shell.name}
                    {isDefault && <span className="local-default-pill">默认</span>}
                  </strong>
                  <code>{shell.executable}{shell.args.length ? ` ${shell.args.join(' ')}` : ''}</code>
                </div>
                <div className="local-row-actions">
                  <button
                    type="button"
                    className="secondary-button"
                    disabled={busy || isDefault}
                    onClick={() => void handleSetDefault(shell.id)}
                  >
                    {isDefault ? '已默认' : '设为默认'}
                  </button>
                  <button
                    type="button"
                    className="primary-button"
                    onClick={() => onOpenLocalSession(shell.id, shell.name)}
                  >
                    打开
                  </button>
                </div>
              </div>
            )
          })
        )}
      </div>

      <div className="local-section-header">
        <div>
          <strong>自定义本地配置</strong>
          <span>配置保存在本机，附加环境变量仅用于本地进程，不会写入诊断日志或工作区快照。</span>
        </div>
        <button
          type="button"
          className="primary-button"
          onClick={() => { setError(undefined); setEditor(emptyEditor()) }}
        >
          <Icon name="plus" />新建配置
        </button>
      </div>

      <div className="settings-card local-shell-list">
        {snapshot.profiles.length === 0 ? (
          <div className="local-empty-note">暂无自定义本地配置。可点击“新建配置”保存常用目录或环境变量模板。</div>
        ) : (
          snapshot.profiles.map((profile) => {
            const isDefault = snapshot.defaultProfileId === profile.id
            return (
              <div className="setting-row local-shell-row" key={profile.id}>
                <span className="local-kind-badge">{formatShellKindBadge(profile.shellKind)}</span>
                <div className="local-shell-meta">
                  <strong>
                    {profile.name}
                    {isDefault && <span className="local-default-pill">默认</span>}
                  </strong>
                  <code>
                    {profile.executable}
                    {profile.workingDirectory ? ` · ${profile.workingDirectory}` : ''}
                    {profile.env.length > 0 ? ` · ${profile.env.length} 项环境变量` : ''}
                  </code>
                </div>
                <div className="local-row-actions">
                  <button type="button" className="secondary-button" disabled={busy || isDefault} onClick={() => void handleSetDefault(profile.id)}>
                    {isDefault ? '已默认' : '设为默认'}
                  </button>
                  <button type="button" className="secondary-button" onClick={() => { setError(undefined); setEditor(editorFromProfile(profile)) }}>
                    编辑
                  </button>
                  <button type="button" className="secondary-button danger" disabled={busy} onClick={() => void handleDelete(profile)}>
                    删除
                  </button>
                  <button type="button" className="primary-button" onClick={() => onOpenLocalSession(profile.id, profile.name)}>
                    打开
                  </button>
                </div>
              </div>
            )
          })
        )}
      </div>

      {editor && (
        <form className="settings-card local-profile-editor" onSubmit={(event) => void handleSave(event)}>
          <div className="local-editor-head">
            <strong>{editor.id ? '编辑本地终端配置' : '新建本地终端配置'}</strong>
            <span>{formatShellKindLabel(editor.shellKind)}</span>
          </div>
          <div className="local-editor-grid">
            <label className="form-field">
              <span>配置名称</span>
              <input
                value={editor.name}
                onChange={(event) => setEditor({ ...editor, name: event.target.value })}
                placeholder="例如：项目后端 PowerShell"
                maxLength={64}
              />
            </label>
            <label className="form-field">
              <span>Shell 类型</span>
              <select
                value={editor.shellKind}
                onChange={(event) => setEditor({ ...editor, shellKind: event.target.value as LocalShellKind })}
              >
                <option value="pwsh">PowerShell 7</option>
                <option value="powershell">Windows PowerShell</option>
                <option value="cmd">CMD</option>
                <option value="git-bash">Git Bash</option>
                <option value="wsl">WSL</option>
                <option value="custom">自定义 Shell</option>
              </select>
            </label>
            <label className="form-field local-editor-wide">
              <span>可执行文件路径</span>
              <div className="path-input">
                <input
                  value={editor.executable}
                  onChange={(event) => setEditor({ ...editor, executable: event.target.value })}
                  placeholder="pwsh.exe 或 C:\\Program Files\\PowerShell\\7\\pwsh.exe"
                />
                <button type="button" onClick={() => void pickExecutable()}>浏览</button>
              </div>
            </label>
            <label className="form-field local-editor-wide">
              <span>启动参数 <em>空格分隔，例如 -NoLogo</em></span>
              <input
                value={editor.argsText}
                onChange={(event) => setEditor({ ...editor, argsText: event.target.value })}
                placeholder="-NoLogo"
              />
            </label>
            <label className="form-field local-editor-wide">
              <span>初始工作目录 <em>可选，留空使用用户主目录</em></span>
              <div className="path-input">
                <input
                  value={editor.workingDirectory}
                  onChange={(event) => setEditor({ ...editor, workingDirectory: event.target.value })}
                  placeholder="D:\\workspace"
                />
                <button type="button" onClick={() => void pickWorkingDir()}>选择目录</button>
              </div>
            </label>
          </div>

          <div className="local-env-section">
            <div className="local-env-head">
              <span>附加环境变量（仅注入本地 PTY 进程）</span>
              <button
                type="button"
                className="secondary-button"
                onClick={() => setEditor({ ...editor, env: [...editor.env, { key: '', value: '' }] })}
              >
                + 添加变量
              </button>
            </div>
            {editor.env.map((entry, index) => (
              <div className="local-env-row" key={index}>
                <input
                  value={entry.key}
                  onChange={(event) => {
                    const next = [...editor.env]
                    next[index] = { ...next[index], key: event.target.value }
                    setEditor({ ...editor, env: next })
                  }}
                  placeholder="变量名 (如 TERM)"
                  aria-label="环境变量名"
                />
                <input
                  value={entry.value}
                  onChange={(event) => {
                    const next = [...editor.env]
                    next[index] = { ...next[index], value: event.target.value }
                    setEditor({ ...editor, env: next })
                  }}
                  placeholder="变量值"
                  aria-label="环境变量值"
                />
                <button
                  type="button"
                  className="secondary-button danger"
                  onClick={() => setEditor({ ...editor, env: editor.env.filter((_, i) => i !== index) })}
                >
                  移除
                </button>
              </div>
            ))}
          </div>

          <div className="local-editor-actions">
            <button type="button" className="secondary-button" onClick={() => setEditor(undefined)}>取消</button>
            <button type="submit" className="primary-button" disabled={busy}>保存配置</button>
          </div>
        </form>
      )}
    </>
  )
}

function splitArgs(raw: string): string[] {
  const args: string[] = []
  let current = ''
  let quote: '"' | '\'' | undefined
  for (let i = 0; i < raw.length; i += 1) {
    const ch = raw[i]
    if (quote) {
      if (ch === quote) {
        quote = undefined
      } else {
        current += ch
      }
    } else if (ch === '"' || ch === '\'') {
      quote = ch
    } else if (/\s/.test(ch)) {
      if (current.length > 0) {
        args.push(current)
        current = ''
      }
    } else {
      current += ch
    }
  }
  if (current.length > 0) args.push(current)
  return args
}
