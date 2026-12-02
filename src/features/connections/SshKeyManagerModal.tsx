import { useEffect, useState } from 'react'
import { homeDir, join } from '@tauri-apps/api/path'
import { open, save } from '@tauri-apps/plugin-dialog'
import { Icon } from '../../components/Icon'
import type { DeployPublicKeyResult, GeneratedSshKeyInfo, SshKeyAlgorithm } from '../../domain/connection/types'
import type { SessionState } from '../../domain/session/types'
import { deploySshPublicKey, generateSshKey, normalizeCommandError } from '../../lib/ipc'

interface SshKeyManagerModalProps {
  open: boolean
  sessions: SessionState[]
  onClose: () => void
}

export function SshKeyManagerModal({ open: visible, sessions, onClose }: SshKeyManagerModalProps) {
  const [tab, setTab] = useState<'generate' | 'deploy'>('generate')
  const [algorithm, setAlgorithm] = useState<SshKeyAlgorithm>('ed25519')
  const [comment, setComment] = useState('')
  const [passphrase, setPassphrase] = useState('')
  const [outputPath, setOutputPath] = useState('')
  const [overwrite, setOverwrite] = useState(false)
  const [generated, setGenerated] = useState<GeneratedSshKeyInfo>()

  const sshSessions = sessions.filter((session) => session.backend !== 'localPty' && session.status === 'connected')
  const [selectedSessionId, setSelectedSessionId] = useState('')
  const [publicKeyPath, setPublicKeyPath] = useState('')
  const [publicKeyText, setPublicKeyText] = useState('')
  const [deployResult, setDeployResult] = useState<DeployPublicKeyResult>()

  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string>()
  const [copied, setCopied] = useState(false)

  useEffect(() => {
    if (!visible) {
      setError(undefined)
      setDeployResult(undefined)
      setCopied(false)
      return
    }
    if (!selectedSessionId && sshSessions.length > 0) {
      setSelectedSessionId(sshSessions[0].id)
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !busy) onClose()
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [busy, onClose, selectedSessionId, sshSessions, visible])

  if (!visible) return null

  const chooseOutputPath = async () => {
    let defaultPath: string | undefined
    const filename = algorithm === 'ed25519' ? 'id_ed25519_terminalt' : `id_${algorithm}_terminalt`
    try {
      defaultPath = await join(await homeDir(), '.ssh', filename)
    } catch {
      defaultPath = filename
    }
    const selected = await save({ defaultPath, title: '选择私钥保存位置' })
    if (typeof selected === 'string') setOutputPath(selected)
  }

  const choosePublicKeyFile = async () => {
    let defaultPath: string | undefined
    try {
      defaultPath = await join(await homeDir(), '.ssh')
    } catch {
      // Browser preview fallback
    }
    const selected = await open({ multiple: false, directory: false, defaultPath, title: '选择 OpenSSH 公钥文件 (.pub)' })
    if (typeof selected === 'string') {
      setPublicKeyPath(selected)
      setPublicKeyText('')
    }
  }

  const handleGenerate = async () => {
    setError(undefined)
    setGenerated(undefined)
    setCopied(false)
    setBusy(true)
    try {
      const info = await generateSshKey({
        algorithm,
        comment: comment.trim() || undefined,
        passphrase: passphrase || undefined,
        outputPath: outputPath.trim(),
        overwrite,
      })
      setGenerated(info)
      setPassphrase('')
      setPublicKeyPath(info.publicKeyPath)
      setPublicKeyText(info.publicKeyOpenssh)
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setBusy(false)
    }
  }

  const handleDeploy = async () => {
    setError(undefined)
    setDeployResult(undefined)
    setBusy(true)
    try {
      const result = await deploySshPublicKey({
        sessionId: selectedSessionId,
        publicKeyPath: publicKeyText.trim() ? undefined : publicKeyPath.trim() || undefined,
        publicKeyOpenssh: publicKeyText.trim() || undefined,
      })
      setDeployResult(result)
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="dialog-backdrop" role="presentation">
      <section className="connection-dialog stage15-modal" role="dialog" aria-modal="true" aria-labelledby="ssh-key-manager-title">
        <header className="dialog-header">
          <div>
            <span className="eyebrow">SSH KEY MANAGEMENT</span>
            <h2 id="ssh-key-manager-title">SSH 密钥生成与公钥部署</h2>
            <p>生成高强度 Ed25519/RSA 密钥对，并通过 SFTP 原子追加到远端 ~/.ssh/authorized_keys（0700/0600）。</p>
          </div>
          <button className="dialog-close" type="button" onClick={onClose} disabled={busy} aria-label="关闭"><Icon name="close" /></button>
        </header>

        <div className="modal-tabs" role="tablist">
          <button type="button" role="tab" aria-selected={tab === 'generate'} className={tab === 'generate' ? 'active' : ''} onClick={() => { setTab('generate'); setError(undefined) }}>
            生成密钥对
          </button>
          <button type="button" role="tab" aria-selected={tab === 'deploy'} className={tab === 'deploy' ? 'active' : ''} onClick={() => { setTab('deploy'); setError(undefined) }}>
            部署公钥到服务器
          </button>
        </div>

        <div className="connection-form">
          {tab === 'generate' ? (
            <>
              <div className="form-grid">
                <label className="form-field">
                  <span>密钥算法</span>
                  <select value={algorithm} onChange={(event) => setAlgorithm(event.target.value as SshKeyAlgorithm)}>
                    <option value="ed25519">Ed25519（推荐）</option>
                    <option value="rsa2048">RSA 2048</option>
                    <option value="rsa4096">RSA 4096</option>
                  </select>
                </label>
                <label className="form-field">
                  <span>密钥注释（可选）</span>
                  <input value={comment} onChange={(event) => setComment(event.target.value)} placeholder="user@host" maxLength={128} />
                </label>
              </div>
              <label className="form-field">
                <span>保存私钥路径</span>
                <div className="path-input">
                  <input value={outputPath} onChange={(event) => setOutputPath(event.target.value)} placeholder="例如 C:\Users\you\.ssh\id_ed25519" />
                  <button type="button" onClick={() => void chooseOutputPath()}><Icon name="folder" />浏览</button>
                </div>
              </label>
              <label className="form-field">
                <span>私钥保护口令（可选，留空生成无口令私钥）</span>
                <input type="password" value={passphrase} onChange={(event) => setPassphrase(event.target.value)} autoComplete="new-password" />
              </label>
              <label className="remember-row">
                <input type="checkbox" checked={overwrite} onChange={(event) => setOverwrite(event.target.checked)} />
                <span>如目标文件已存在则覆盖</span>
              </label>
              {generated && (
                <div className="generated-key-summary">
                  <strong>已生成 {generated.algorithm} 密钥对{generated.encrypted ? '（已加密保护）' : ''}</strong>
                  <code>指纹：{generated.fingerprintSha256}</code>
                  <code>私钥：{generated.privateKeyPath}</code>
                  <code>公钥：{generated.publicKeyPath}</code>
                  <textarea readOnly rows={3} value={generated.publicKeyOpenssh} aria-label="生成的 OpenSSH 公钥" />
                  <div className="inline-actions-row">
                    <button className="secondary-button" type="button" onClick={() => { void navigator.clipboard.writeText(generated.publicKeyOpenssh); setCopied(true) }}>
                      {copied ? '已复制公钥' : '复制公钥'}
                    </button>
                    <button className="primary-button" type="button" onClick={() => setTab('deploy')}>去部署到服务器</button>
                  </div>
                </div>
              )}
            </>
          ) : (
            <>
              <label className="form-field">
                <span>目标 SSH 会话</span>
                <select value={selectedSessionId} onChange={(event) => setSelectedSessionId(event.target.value)}>
                  {sshSessions.length === 0 ? (
                    <option value="">当前没有已连接的远程 SSH 会话</option>
                  ) : (
                    sshSessions.map((session) => (
                      <option key={session.id} value={session.id}>{session.title}</option>
                    ))
                  )}
                </select>
              </label>
              <label className="form-field">
                <span>从公钥文件加载（.pub）</span>
                <div className="path-input">
                  <input value={publicKeyPath} onChange={(event) => setPublicKeyPath(event.target.value)} placeholder="选择 .pub 公钥文件" />
                  <button type="button" onClick={() => void choosePublicKeyFile()}><Icon name="folder" />选择</button>
                </div>
              </label>
              <label className="form-field">
                <span>或直接粘贴 OpenSSH 公钥内容</span>
                <textarea rows={4} value={publicKeyText} onChange={(event) => setPublicKeyText(event.target.value)} placeholder="ssh-ed25519 AAAA... comment" />
              </label>
              {deployResult && (
                <div className="test-success" role="status">
                  <Icon name="shield" />
                  {deployResult.alreadyPresent
                    ? `公钥已存在于 ${deployResult.remotePath}（已校验权限 0600 · ${deployResult.fingerprintSha256}）`
                    : `已原子部署到 ${deployResult.remotePath}（${deployResult.fingerprintSha256}）`}
                </div>
              )}
            </>
          )}
        </div>

        {error && <div className="connection-error" role="alert"><strong>{error}</strong></div>}

        <footer className="dialog-actions">
          <button className="secondary-button" type="button" onClick={onClose} disabled={busy}>关闭</button>
          {tab === 'generate' ? (
            <button className="primary-button" type="button" onClick={() => void handleGenerate()} disabled={busy || !outputPath.trim()}>
              {busy ? '正在生成…' : '生成密钥对'}
            </button>
          ) : (
            <button className="primary-button" type="button" onClick={() => void handleDeploy()} disabled={busy || !selectedSessionId || (!publicKeyPath.trim() && !publicKeyText.trim())}>
              {busy ? '正在部署…' : '原子部署公钥'}
            </button>
          )}
        </footer>
      </section>
    </div>
  )
}
