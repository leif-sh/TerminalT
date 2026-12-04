import { useEffect, useState } from 'react'
import { homeDir, join } from '@tauri-apps/api/path'
import { open } from '@tauri-apps/plugin-dialog'
import { Icon } from '../../components/Icon'
import { useDialog } from '../../components/dialogContext'
import type { AgentIdentityInfo, AuthType, IdentityProfile, SaveIdentityRequest } from '../../domain/connection/types'
import { deleteIdentityProfile, listSshAgentIdentities, normalizeCommandError, saveIdentityProfile } from '../../lib/ipc'

interface IdentityManagerModalProps {
  open: boolean
  identities: IdentityProfile[]
  onClose: () => void
  onChanged: () => Promise<void>
}

interface IdentityDraft {
  id?: string
  name: string
  username: string
  authType: AuthType
  secret: string
  rememberCredential: boolean
  privateKeyPath: string
  certificatePath: string
  agentKeyFingerprint: string
  note: string
}

const emptyDraft: IdentityDraft = {
  name: '',
  username: '',
  authType: 'password',
  secret: '',
  rememberCredential: true,
  privateKeyPath: '',
  certificatePath: '',
  agentKeyFingerprint: '',
  note: '',
}

function draftFromIdentity(identity: IdentityProfile): IdentityDraft {
  return {
    id: identity.id,
    name: identity.name,
    username: identity.username,
    authType: identity.authType,
    secret: '',
    rememberCredential: Boolean(identity.credentialRef),
    privateKeyPath: identity.privateKeyPath ?? '',
    certificatePath: identity.certificatePath ?? '',
    agentKeyFingerprint: identity.agentKeyFingerprint ?? '',
    note: identity.note ?? '',
  }
}

export function IdentityManagerModal({ open: visible, identities, onClose, onChanged }: IdentityManagerModalProps) {
  const dialog = useDialog()
  const [draft, setDraft] = useState<IdentityDraft>(emptyDraft)
  const [showSecret, setShowSecret] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string>()
  const [status, setStatus] = useState<string>()
  const [agentIdentities, setAgentIdentities] = useState<AgentIdentityInfo[]>()

  useEffect(() => {
    if (!visible) {
      setDraft(emptyDraft)
      setError(undefined)
      setStatus(undefined)
      setShowSecret(false)
      return
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !busy) onClose()
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [busy, onClose, visible])

  useEffect(() => {
    if (!visible || draft.authType !== 'agent') return
    let disposed = false
    void listSshAgentIdentities()
      .then((items) => { if (!disposed) setAgentIdentities(items) })
      .catch(() => { if (!disposed) setAgentIdentities([]) })
    return () => { disposed = true }
  }, [draft.authType, visible])

  if (!visible) return null

  const selectKeyFile = async () => {
    let defaultPath: string | undefined
    try {
      defaultPath = await join(await homeDir(), '.ssh')
    } catch {
      // Browser preview fallback
    }
    const selected = await open({ multiple: false, directory: false, title: '选择私钥文件', defaultPath })
    if (typeof selected === 'string') setDraft((current) => ({ ...current, privateKeyPath: selected }))
  }

  const selectCertFile = async () => {
    let defaultPath: string | undefined
    try {
      defaultPath = await join(await homeDir(), '.ssh')
    } catch {
      // Browser preview fallback
    }
    const selected = await open({ multiple: false, directory: false, title: '选择 OpenSSH 用户证书（-cert.pub）', defaultPath })
    if (typeof selected === 'string') setDraft((current) => ({ ...current, certificatePath: selected }))
  }

  const submit = async () => {
    setError(undefined)
    setStatus(undefined)
    const request: SaveIdentityRequest = {
      id: draft.id,
      name: draft.name.trim(),
      username: draft.username.trim(),
      authType: draft.authType,
      secret: draft.secret || undefined,
      rememberCredential: ['password', 'privateKey'].includes(draft.authType) && draft.rememberCredential,
      privateKeyPath: draft.authType === 'privateKey' ? draft.privateKeyPath.trim() : undefined,
      certificatePath: draft.authType === 'privateKey' ? draft.certificatePath.trim() || undefined : undefined,
      agentKeyFingerprint: draft.authType === 'agent' ? draft.agentKeyFingerprint || undefined : undefined,
      note: draft.note.trim() || undefined,
    }
    setBusy(true)
    try {
      const saved = await saveIdentityProfile(request)
      await onChanged()
      setDraft(draftFromIdentity(saved))
      setStatus(`已保存凭据模板“${saved.name}”`)
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setBusy(false)
    }
  }

  const remove = async (identity: IdentityProfile) => {
    const confirmed = await dialog.confirm({
      title: `删除凭据模板“${identity.name}”`,
      message: '将从配置和 Windows 凭据库中移除该模板；若仍有连接引用则无法删除。',
      confirmLabel: '确认删除',
      danger: true,
    })
    if (!confirmed) return
    setError(undefined)
    setStatus(undefined)
    setBusy(true)
    try {
      await deleteIdentityProfile(identity.id)
      await onChanged()
      if (draft.id === identity.id) setDraft(emptyDraft)
      setStatus(`已删除模板“${identity.name}”`)
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="dialog-backdrop" role="presentation">
      <section className="connection-dialog stage15-modal" role="dialog" aria-modal="true" aria-labelledby="identity-manager-title">
        <header className="dialog-header">
          <div>
            <span className="eyebrow">SHARED IDENTITIES</span>
            <h2 id="identity-manager-title">共享凭据与身份模板</h2>
            <p>统一管理多台服务器复用的用户名、私钥或 Windows 凭据库密码，导出配置时绝不包含秘密。</p>
          </div>
          <button className="dialog-close" type="button" onClick={onClose} disabled={busy} aria-label="关闭"><Icon name="close" /></button>
        </header>

        <div className="stage15-modal-body identity-split">
          <div className="identity-list-pane">
            <div className="identity-list-header">
              <strong>已有模板 ({identities.length})</strong>
              <button className="secondary-button compact-btn" type="button" onClick={() => { setDraft(emptyDraft); setError(undefined); setStatus(undefined) }}>
                <Icon name="plus" />新建模板
              </button>
            </div>
            {identities.length === 0 ? (
              <p className="muted-hint">尚未创建共享凭据模板，可在右侧新增。</p>
            ) : (
              <div className="identity-cards">
                {identities.map((item) => (
                  <div key={item.id} className={draft.id === item.id ? 'identity-card active' : 'identity-card'}>
                    <button type="button" className="identity-card-main" onClick={() => { setDraft(draftFromIdentity(item)); setError(undefined); setStatus(undefined) }}>
                      <strong>{item.name}</strong>
                      <span>{item.username} · {formatAuthLabel(item.authType)}{item.credentialRef ? ' · 已存凭据库' : ''}</span>
                    </button>
                    <button type="button" className="identity-delete-btn" aria-label={`删除${item.name}`} onClick={() => void remove(item)}>×</button>
                  </div>
                ))}
              </div>
            )}
          </div>

          <div className="connection-form compact-form">
            <label className="form-field">
              <span>模板名称</span>
              <input value={draft.name} onChange={(event) => setDraft((current) => ({ ...current, name: event.target.value }))} placeholder="例如：生产 Ops 账户" maxLength={64} />
            </label>
            <label className="form-field">
              <span>登录用户名</span>
              <input value={draft.username} onChange={(event) => setDraft((current) => ({ ...current, username: event.target.value }))} placeholder="root / ubuntu / deploy" maxLength={128} />
            </label>
            <fieldset className="auth-selector">
              <legend>认证方式</legend>
              <button className={draft.authType === 'password' ? 'active' : ''} type="button" onClick={() => setDraft((current) => ({ ...current, authType: 'password' }))}>密码</button>
              <button className={draft.authType === 'privateKey' ? 'active' : ''} type="button" onClick={() => setDraft((current) => ({ ...current, authType: 'privateKey' }))}>私钥</button>
              <button className={draft.authType === 'keyboardInteractive' ? 'active' : ''} type="button" onClick={() => setDraft((current) => ({ ...current, authType: 'keyboardInteractive' }))}>交互验证</button>
              <button className={draft.authType === 'agent' ? 'active' : ''} type="button" onClick={() => setDraft((current) => ({ ...current, authType: 'agent' }))}>SSH Agent</button>
            </fieldset>

            {draft.authType === 'password' && (
              <label className="form-field">
                <span>密码{draft.id && draft.rememberCredential ? '（留空保持已存凭据）' : ''}</span>
                <div className="secret-input">
                  <input type={showSecret ? 'text' : 'password'} value={draft.secret} onChange={(event) => setDraft((current) => ({ ...current, secret: event.target.value }))} />
                  <button type="button" onClick={() => setShowSecret((value) => !value)}>{showSecret ? '隐藏' : '显示'}</button>
                </div>
              </label>
            )}

            {draft.authType === 'privateKey' && (
              <>
                <label className="form-field">
                  <span>私钥文件</span>
                  <div className="path-input">
                    <input value={draft.privateKeyPath} onChange={(event) => setDraft((current) => ({ ...current, privateKeyPath: event.target.value }))} placeholder="选择 OpenSSH 私钥" />
                    <button type="button" onClick={() => void selectKeyFile()}><Icon name="folder" />选择</button>
                  </div>
                </label>
                <label className="form-field">
                  <span>OpenSSH 用户证书（可选）</span>
                  <div className="path-input">
                    <input value={draft.certificatePath} onChange={(event) => setDraft((current) => ({ ...current, certificatePath: event.target.value }))} placeholder="选择 -cert.pub 证书文件" />
                    <button type="button" onClick={() => void selectCertFile()}><Icon name="folder" />选择</button>
                  </div>
                </label>
                <label className="form-field">
                  <span>私钥口令（可选）</span>
                  <div className="secret-input">
                    <input type={showSecret ? 'text' : 'password'} value={draft.secret} onChange={(event) => setDraft((current) => ({ ...current, secret: event.target.value }))} />
                    <button type="button" onClick={() => setShowSecret((value) => !value)}>{showSecret ? '隐藏' : '显示'}</button>
                  </div>
                </label>
              </>
            )}

            {draft.authType === 'agent' && agentIdentities && agentIdentities.length > 0 && (
              <label className="form-field">
                <span>首选 Agent 公钥</span>
                <select value={draft.agentKeyFingerprint} onChange={(event) => setDraft((current) => ({ ...current, agentKeyFingerprint: event.target.value }))}>
                  <option value="">自动尝试全部公钥</option>
                  {agentIdentities.map((identity) => (
                    <option key={identity.fingerprintSha256} value={identity.fingerprintSha256}>
                      {identity.isHardwareKey ? '[FIDO2/SK] ' : ''}
                      {identity.isCertificate ? '[CERT] ' : ''}
                      {identity.algorithm} · {identity.comment || identity.fingerprintSha256}
                    </option>
                  ))}
                </select>
              </label>
            )}

            {(draft.authType === 'password' || draft.authType === 'privateKey') && (
              <label className="remember-row">
                <input type="checkbox" checked={draft.rememberCredential} onChange={(event) => setDraft((current) => ({ ...current, rememberCredential: event.target.checked }))} />
                <span>保存秘密到 Windows 凭据库</span>
              </label>
            )}

            <label className="form-field">
              <span>备注（可选）</span>
              <input value={draft.note} onChange={(event) => setDraft((current) => ({ ...current, note: event.target.value }))} maxLength={500} placeholder="用途说明" />
            </label>
          </div>
        </div>

        {error && <div className="connection-error" role="alert"><strong>{error}</strong></div>}
        {status && <div className="test-success" role="status"><Icon name="shield" />{status}</div>}

        <footer className="dialog-actions">
          <button className="secondary-button" type="button" onClick={onClose} disabled={busy}>关闭</button>
          <button className="primary-button" type="button" onClick={() => void submit()} disabled={busy || !draft.name.trim() || !draft.username.trim()}>
            {draft.id ? '更新模板' : '保存模板'}
          </button>
        </footer>
      </section>
    </div>
  )
}

function formatAuthLabel(authType: AuthType): string {
  switch (authType) {
    case 'password': return '密码'
    case 'privateKey': return '私钥'
    case 'keyboardInteractive': return '交互验证'
    case 'agent': return 'SSH Agent'
  }
}
