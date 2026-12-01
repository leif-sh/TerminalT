import { useCallback, useEffect, useRef, useState } from 'react'
import { useDialog } from '../../components/dialogContext'
import type { TerminalSettings } from '../../domain/terminal/settings'
import {
  UpdateSession,
  type UpdateCandidate,
  type UpdateError,
  type UpdateProgress,
  type UpdateState,
  updateRuntimeSummary,
} from '../../domain/update/updateService'

interface UpdateSettingsProps {
  currentVersion: string
  settings: TerminalSettings
  onChange: (settings: TerminalSettings) => void
}

export function UpdateSettings({ currentVersion, settings, onChange }: UpdateSettingsProps) {
  const dialog = useDialog()
  const sessionRef = useRef(new UpdateSession())
  const [state, setState] = useState<UpdateState>('idle')
  const [candidate, setCandidate] = useState<UpdateCandidate>()
  const [progress, setProgress] = useState<UpdateProgress>({ downloadedBytes: 0 })
  const [error, setError] = useState<UpdateError>()

  const recordResult = useCallback((result: string) => {
    onChange({
      ...settings,
      lastUpdateCheckAt: new Date().toISOString(),
      lastUpdateCheckResult: result,
    })
  }, [onChange, settings])

  const checkNow = useCallback(async (background = false) => {
    setState('checking')
    setError(undefined)
    try {
      await sessionRef.current.close()
      const next = await sessionRef.current.check()
      setCandidate(next ?? undefined)
      setState(next ? 'available' : 'idle')
      recordResult(next ? `发现 ${next.version}` : '已是最新版本')
    } catch (cause) {
      const updateFailure = cause as UpdateError
      setError(updateFailure)
      setState('failed')
      recordResult(background ? '启动检查失败（非阻断）' : `${updateFailure.code}：${updateFailure.message}`)
    }
  }, [recordResult])

  useEffect(() => () => { void sessionRef.current.close() }, [])

  const download = async () => {
    setState('downloading')
    setError(undefined)
    setProgress({ downloadedBytes: 0 })
    try {
      await sessionRef.current.download((next) => setProgress((previous) => ({
        downloadedBytes: next.downloadedBytes,
        totalBytes: next.totalBytes ?? previous.totalBytes,
      })))
      setState('ready')
    } catch (cause) {
      setError(cause as UpdateError)
      setState('failed')
    }
  }

  const install = async () => {
    if (!candidate) return
    const summary = await updateRuntimeSummary().catch(() => ({ sessions: 0, transfers: 0, tunnels: 0 }))
    const active = summary.sessions + summary.transfers + summary.tunnels
    const impact = active > 0
      ? `当前有 ${summary.sessions} 个会话、${summary.transfers} 个传输、${summary.tunnels} 个隧道，将在安装前有界关闭。`
      : '应用将退出并由安装器完成更新。'
    if (!await dialog.confirm({ title: `安装 TerminalT ${candidate.version}`, message: `${impact}\n\n当前版本和用户数据在安装失败时保持不变。`, confirmLabel: '立即安装' })) return
    setState('installing')
    setError(undefined)
    try {
      await sessionRef.current.install()
    } catch (cause) {
      setError(cause as UpdateError)
      setState('failed')
    }
  }

  const percent = progress.totalBytes
    ? Math.min(100, Math.round((progress.downloadedBytes / progress.totalBytes) * 100))
    : undefined

  return (
    <>
      <header>
        <span className="eyebrow">SECURE UPDATE</span>
        <h2>安全更新</h2>
        <p>稳定通道只接受固定 HTTPS 更新源和应用内公钥验证通过的签名包。</p>
      </header>
      <div className="settings-card update-card">
        <div className="update-version-row">
          <div><span>当前版本</span><strong>{currentVersion}</strong></div>
          <span className="update-channel">STABLE</span>
          <button type="button" disabled={state === 'checking' || state === 'downloading' || state === 'installing'} onClick={() => void checkNow()}>
            {state === 'checking' ? '正在检查…' : '检查更新'}
          </button>
        </div>
        <label className="update-startup-setting">
          <input type="checkbox" checked={settings.checkUpdatesOnStartup} onChange={(event) => onChange({ ...settings, checkUpdatesOnStartup: event.target.checked })} />
          <span><strong>启动后检查更新</strong><small>默认开启，不阻塞首屏；失败只在此处记录。</small></span>
        </label>
        <div className="update-last-check">
          <span>最近检查</span>
          <strong>{settings.lastUpdateCheckResult ?? '尚未检查'}</strong>
          {settings.lastUpdateCheckAt && <time dateTime={settings.lastUpdateCheckAt}>{new Date(settings.lastUpdateCheckAt).toLocaleString()}</time>}
        </div>
      </div>

      {candidate && (
        <div className="settings-card update-release-card">
          <div className="update-release-heading"><span>可用版本</span><strong>{candidate.version}</strong>{candidate.date && <time>{new Date(candidate.date).toLocaleDateString()}</time>}</div>
          {candidate.schemaMigration && <p className="update-migration-warning">此版本包含数据迁移。更新前会保留原始配置，迁移失败时阻止写入新格式。</p>}
          <pre>{candidate.notes || '此版本未提供发布说明。'}</pre>
          {state === 'downloading' && (
            <div className="update-download" aria-live="polite">
              <progress max={progress.totalBytes ?? 1} value={progress.totalBytes ? progress.downloadedBytes : undefined} />
              <span>{percent === undefined ? '正在下载并验证签名…' : `已下载 ${percent}%`}</span>
              <button type="button" onClick={() => void sessionRef.current.cancel()}>取消本次更新</button>
            </div>
          )}
          <div className="update-actions">
            {state === 'available' && <button type="button" onClick={() => void download()}>下载并验证</button>}
            {state === 'ready' && <button type="button" onClick={() => void install()}>安装并重启</button>}
            {state === 'installing' && <button type="button" disabled>正在交给安装器…</button>}
          </div>
        </div>
      )}

      {error && <div className="update-error" role="alert"><strong>{error.code}</strong><span>{error.message}</span>{error.technicalDetails && <details><summary>技术详情</summary><code>{error.technicalDetails}</code></details>}</div>}
      <div className="architecture-note update-security-note">
        <span className="update-security-mark">✓</span>
        <div><strong>签名失败时更新路径会关闭</strong><span>不能跳过签名校验；下载或安装失败不会覆盖当前可执行文件。</span></div>
      </div>
    </>
  )
}

export function UpdateStartupCheck({ currentVersion, settings, onChange }: UpdateSettingsProps) {
  const started = useRef(false)
  const settingsRef = useRef(settings)
  const onChangeRef = useRef(onChange)
  settingsRef.current = settings
  onChangeRef.current = onChange
  useEffect(() => {
    if (!settings.checkUpdatesOnStartup || started.current || !/^\d/.test(currentVersion)) return
    started.current = true
    const session = new UpdateSession()
    const timer = window.setTimeout(() => {
      void session.check()
        .then((candidate) => onChangeRef.current({
          ...settingsRef.current,
          lastUpdateCheckAt: new Date().toISOString(),
          lastUpdateCheckResult: candidate ? `发现 ${candidate.version}` : '已是最新版本',
        }))
        .catch(() => onChangeRef.current({
          ...settingsRef.current,
          lastUpdateCheckAt: new Date().toISOString(),
          lastUpdateCheckResult: '启动检查失败（非阻断）',
        }))
    }, 1_200)
    return () => { window.clearTimeout(timer); void session.close() }
  }, [currentVersion, settings.checkUpdatesOnStartup])
  return null
}
