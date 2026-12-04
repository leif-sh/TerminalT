import { useEffect, useMemo, useState } from 'react'
import { Icon } from '../../components/Icon'
import {
  CONTAINER_SHELL_PRESETS,
  filterContainerTargets,
  type ContainerDiscoveryResult,
  type ContainerTarget,
  type StartContainerSessionRequest,
} from '../../domain/containers/types'
import { useI18n } from '../../lib/i18n'
import { detectContainerTargets, normalizeCommandError } from '../../lib/ipc'

interface ContainerQuickModalProps {
  open: boolean
  onClose: () => void
  onConnect: (request: StartContainerSessionRequest) => Promise<void>
}

export function ContainerQuickModal({ open, onClose, onConnect }: ContainerQuickModalProps) {
  const { locale, t } = useI18n()
  const [discovery, setDiscovery] = useState<ContainerDiscoveryResult>()
  const [loading, setLoading] = useState(false)
  const [busy, setBusy] = useState(false)
  const [query, setQuery] = useState('')
  const [shell, setShell] = useState('/bin/sh')
  const [error, setError] = useState<string>()

  const refresh = async () => {
    setLoading(true)
    setError(undefined)
    try {
      setDiscovery(await detectContainerTargets())
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    if (!open) {
      setError(undefined)
      return
    }
    void refresh()
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !busy) onClose()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [busy, onClose, open])

  const filtered = useMemo(
    () => filterContainerTargets(discovery?.targets ?? [], query),
    [discovery?.targets, query],
  )

  if (!open) return null

  const launch = async (target: ContainerTarget) => {
    setBusy(true)
    setError(undefined)
    try {
      await onConnect({
        runtime: target.runtime,
        targetId: target.id,
        namespace: target.namespace,
        podName: target.podName,
        containerName: target.containerName,
        shell: shell.trim() || '/bin/sh',
        title: target.name,
        columns: 100,
        rows: 30,
      })
      onClose()
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="dialog-backdrop" role="presentation">
      <section className="connection-dialog container-modal" role="dialog" aria-modal="true" aria-labelledby="container-modal-title">
        <header className="dialog-header">
          <div>
            <span className="eyebrow">{t('containerModalEyebrow')}</span>
            <h2 id="container-modal-title">{t('containerModalTitle')}</h2>
            <p>{locale === 'en-US' ? 'Attach an interactive ConPTY shell into running Docker containers or Kubernetes pods.' : '自动探测本机 Docker 容器与 Kubernetes Pod，通过 ConPTY 一键进入交互终端。'}</p>
          </div>
          <button className="dialog-close" type="button" onClick={onClose} disabled={busy} aria-label={t('close')}><Icon name="close" /></button>
        </header>

        <div className="container-modal-toolbar">
          <label className="search-field">
            <Icon name="search" />
            <input
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={t('containerSearchPlaceholder')}
              aria-label={t('containerSearchPlaceholder')}
            />
          </label>
          <label className="container-shell-picker">
            <span>{t('containerShellLabel')}</span>
            <input
              list="terminalt-container-shells"
              value={shell}
              onChange={(e) => setShell(e.target.value)}
              maxLength={128}
            />
            <datalist id="terminalt-container-shells">
              {CONTAINER_SHELL_PRESETS.map((item) => <option key={item} value={item} />)}
            </datalist>
          </label>
          <button type="button" className="secondary-button compact-btn" onClick={() => void refresh()} disabled={loading || busy}>
            {loading ? '…' : t('refresh')}
          </button>
        </div>

        {discovery && (
          <div className="container-runtime-status">
            <span className={discovery.dockerAvailable ? 'runtime-pill ok' : 'runtime-pill'}>
              Docker: {discovery.dockerAvailable ? (locale === 'en-US' ? 'Available' : '可用') : (discovery.dockerError ?? 'N/A')}
            </span>
            <span className={discovery.kubernetesAvailable ? 'runtime-pill ok' : 'runtime-pill'}>
              kubectl: {discovery.kubernetesAvailable ? (locale === 'en-US' ? 'Available' : '可用') : (discovery.kubernetesError ?? 'N/A')}
            </span>
          </div>
        )}

        <div className="container-target-list">
          {loading && !discovery ? (
            <p className="muted-hint">{locale === 'en-US' ? 'Scanning Docker & Kubernetes…' : '正在探测容器与 Pod…'}</p>
          ) : filtered.length === 0 ? (
            <p className="muted-hint">{t('containerEmpty')}</p>
          ) : (
            filtered.map((target) => (
              <div className="container-item" key={`${target.runtime}:${target.id}`}>
                <div className="container-item-meta">
                  <strong>
                    <span className={`backend-badge ${target.runtime === 'docker' ? 'local' : 'serial'}`}>
                      {target.runtime === 'docker' ? 'DOCKER' : 'K8S'}
                    </span>
                    {target.name}
                  </strong>
                  <span>{target.subtitle} · {target.status}</span>
                </div>
                <button type="button" className="primary-button compact-btn" disabled={busy} onClick={() => void launch(target)}>
                  {t('containerConnectAction')}
                </button>
              </div>
            ))
          )}
        </div>

        {error && <div className="connection-error" role="alert"><strong>{error}</strong></div>}

        <footer className="dialog-actions">
          <button className="secondary-button" type="button" onClick={onClose} disabled={busy}>{t('close')}</button>
        </footer>
      </section>
    </div>
  )
}
