import { useCallback, useEffect, useState } from 'react'
import { Icon } from './Icon'
import { useI18n } from '../lib/i18n'

export type AppView = 'connections' | 'tunnels' | 'settings'

export interface TitleBarProps {
  view?: AppView
  onSelectView?: (view: AppView) => void
  connectedSessionCount?: number
  commandPaletteShortcut?: string
  onOpenCommandPalette?: () => void
  healthStatus?: 'ready' | 'error' | 'checking'
  healthLabel?: string
  appVersion?: string
  detachedTitle?: string
  onMaximizedChange?: (maximized: boolean) => void
}

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

export function TitleBar({
  view,
  onSelectView,
  connectedSessionCount = 0,
  commandPaletteShortcut,
  onOpenCommandPalette,
  healthStatus = 'checking',
  healthLabel,
  appVersion,
  detachedTitle,
  onMaximizedChange,
}: TitleBarProps) {
  const { t: tr } = useI18n()
  const [isMaximized, setIsMaximized] = useState(false)

  useEffect(() => {
    if (!isTauriRuntime()) return
    let disposed = false
    let unlistenResize: (() => void) | undefined

    const syncMaximized = async () => {
      try {
        const { getCurrentWindow } = await import('@tauri-apps/api/window')
        const appWindow = getCurrentWindow()
        const maximized = await appWindow.isMaximized()
        if (!disposed) {
          setIsMaximized(maximized)
          onMaximizedChange?.(maximized)
        }
        const cleanup = await appWindow.onResized(() => {
          void appWindow.isMaximized().then((next) => {
            if (!disposed) {
              setIsMaximized(next)
              onMaximizedChange?.(next)
            }
          }).catch(() => undefined)
        })
        if (disposed) cleanup()
        else unlistenResize = cleanup
      } catch {
        // Ignore window API errors in preview environments.
      }
    }

    void syncMaximized()
    return () => {
      disposed = true
      unlistenResize?.()
    }
  }, [onMaximizedChange])

  const handleMinimize = useCallback(() => {
    if (!isTauriRuntime()) return
    void import('@tauri-apps/api/window')
      .then(({ getCurrentWindow }) => getCurrentWindow().minimize())
      .catch(() => undefined)
  }, [])

  const handleToggleMaximize = useCallback(() => {
    if (!isTauriRuntime()) return
    void import('@tauri-apps/api/window')
      .then(async ({ getCurrentWindow }) => {
        const appWindow = getCurrentWindow()
        await appWindow.toggleMaximize()
        const next = await appWindow.isMaximized()
        setIsMaximized(next)
        onMaximizedChange?.(next)
      })
      .catch(() => undefined)
  }, [onMaximizedChange])

  const handleClose = useCallback(() => {
    if (!isTauriRuntime()) return
    void import('@tauri-apps/api/window')
      .then(({ getCurrentWindow }) => getCurrentWindow().close())
      .catch(() => undefined)
  }, [])

  const statusTooltip = [
    appVersion && appVersion !== 'browser-preview' ? `v${appVersion}` : undefined,
    healthLabel,
  ].filter(Boolean).join(' · ')

  return (
    <header className="app-titlebar" data-tauri-drag-region>
      <div className="titlebar-left">
        <div className="titlebar-brand" data-tauri-drag-region aria-label={tr('appName')}>
          <span className="brand-mark titlebar-brand-mark" aria-hidden="true">
            <span />
            <span />
            <span />
          </span>
          <span className="titlebar-brand-name" data-tauri-drag-region>{tr('appName')}</span>
        </div>

        {detachedTitle ? (
          <div className="titlebar-detached-info" data-tauri-drag-region>
            <span className="titlebar-detached-pill">DETACHED</span>
            <span className="titlebar-detached-title" data-tauri-drag-region>{detachedTitle}</span>
          </div>
        ) : (
          onSelectView && (
            <nav className="titlebar-nav" aria-label={tr('mainNavigation')}>
              <button
                type="button"
                className={view === 'connections' ? 'titlebar-nav-item active' : 'titlebar-nav-item'}
                onClick={() => onSelectView('connections')}
                aria-current={view === 'connections' ? 'page' : undefined}
              >
                <Icon name="terminal" />
                <span>{tr('workspaceNav')}</span>
                {connectedSessionCount > 0 && (
                  <span
                    className="titlebar-nav-badge"
                    aria-label={`${connectedSessionCount} ${tr('activeSessionsCount')}`}
                  >
                    {connectedSessionCount}
                  </span>
                )}
              </button>
              <button
                type="button"
                className={view === 'tunnels' ? 'titlebar-nav-item active' : 'titlebar-nav-item'}
                onClick={() => onSelectView('tunnels')}
                aria-current={view === 'tunnels' ? 'page' : undefined}
              >
                <Icon name="tunnel" />
                <span>{tr('tunnels')}</span>
              </button>
              <button
                type="button"
                className={view === 'settings' ? 'titlebar-nav-item active' : 'titlebar-nav-item'}
                onClick={() => onSelectView('settings')}
                aria-current={view === 'settings' ? 'page' : undefined}
              >
                <Icon name="settings" />
                <span>{tr('settings')}</span>
              </button>
            </nav>
          )
        )}
      </div>

      <div
        className="titlebar-drag-spacer"
        data-tauri-drag-region
        onDoubleClick={handleToggleMaximize}
      />

      <div className="titlebar-right">
        {!detachedTitle && (healthLabel || appVersion) && (
          <div className="titlebar-status" title={statusTooltip} aria-label={statusTooltip}>
            <span className={`health-dot ${healthStatus === 'error' ? 'error' : healthStatus === 'ready' ? 'ready' : ''}`} />
          </div>
        )}
        {onOpenCommandPalette && (
          <button
            type="button"
            className="titlebar-palette-btn"
            onClick={onOpenCommandPalette}
            title={`${tr('commandPaletteShort')}${commandPaletteShortcut ? ` (${commandPaletteShortcut})` : ''}`}
            aria-label={tr('commandPaletteLabel')}
          >
            <Icon name="command" />
            {commandPaletteShortcut && <kbd>{commandPaletteShortcut}</kbd>}
          </button>
        )}
        <div className="window-controls">
          <button
            type="button"
            className="window-control-btn"
            onClick={handleMinimize}
            aria-label={tr('windowMinimize')}
            title={tr('windowMinimize')}
          >
            <Icon name="minimize" />
          </button>
          <button
            type="button"
            className="window-control-btn"
            onClick={handleToggleMaximize}
            aria-label={isMaximized ? tr('windowRestore') : tr('windowMaximize')}
            title={isMaximized ? tr('windowRestore') : tr('windowMaximize')}
          >
            <Icon name={isMaximized ? 'restore' : 'maximize'} />
          </button>
          <button
            type="button"
            className="window-control-btn close"
            onClick={handleClose}
            aria-label={tr('windowClose')}
            title={tr('windowClose')}
          >
            <Icon name="close" />
          </button>
        </div>
      </div>
    </header>
  )
}
