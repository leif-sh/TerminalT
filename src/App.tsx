import { useCallback, useEffect, useState, type ReactNode } from 'react'
import { open, save } from '@tauri-apps/plugin-dialog'
import './App.css'
import { Icon } from './components/Icon'
import { useSessionController } from './features/sessions/useSessionController'
import { WorkspaceView } from './features/workspace/WorkspaceView'
import { useWorkspaceController } from './features/workspace/useWorkspaceController'
import { useWorkspaceShortcuts } from './features/workspace/useWorkspaceShortcuts'
import { ConnectionDialog } from './features/connections/ConnectionDialog'
import { TunnelsView } from './features/tunnels/TunnelsView'
import { UpdateSettings, UpdateStartupCheck } from './features/updates/UpdateSettings'
import type { ConnectionAssetSnapshot, ConnectionDraft, ConnectionProfile, ConnectionRequest, HostKeyApproval, SaveConnectionRequest } from './domain/connection/types'
import { draftFromProfile, filterConnections, initialConnectionDraft, parseQuickTarget, toReconnectDraft } from './domain/connection/types'
import {
  clearDiagnostics, clearHostKeys, clearRecentTargets, copyConnectionProfile, deleteConnectionGroup, deleteConnectionProfile,
  deleteHostKey, diagnosticsPath, exportConnectionAssets, exportDiagnostics, healthCheck, importConnectionAssets,
  listConnectionAssets, listHostKeys, loadSettings, normalizeCommandError, recordRecentTarget,
  saveConnectionGroup, saveConnectionProfile, saveSettings, type HealthResponse,
  saveWindowState,
} from './lib/ipc'
import { t } from './lib/i18n'
import type { TerminalSettings } from './domain/terminal/settings'
import { normalizeTerminalSettings } from './domain/terminal/settings'
import type { RestorableSessionRef } from './domain/workspace/types'
import { leafNodes } from './domain/workspace/types'

type View = 'connections' | 'tunnels' | 'settings'

function App() {
  const [view, setView] = useState<View>('connections')
  const [health, setHealth] = useState<HealthResponse | null>(null)
  const [healthError, setHealthError] = useState<string>()
  const [connectionDialogOpen, setConnectionDialogOpen] = useState(false)
  const [autoConnectSaved, setAutoConnectSaved] = useState(false)
  const [dialogDraft, setDialogDraft] = useState<ConnectionDraft>()
  const [quickSource, setQuickSource] = useState<string>()
  const [assets, setAssets] = useState<ConnectionAssetSnapshot>()
  const [assetError, setAssetError] = useState<string>()
  const [reconnectSessionId, setReconnectSessionId] = useState<string>()
  const [terminalSettings, setTerminalSettings] = useState(readTerminalSettings)
  const [settingsError, setSettingsError] = useState<string>()
  const [chromeDrawerOpen, setChromeDrawerOpen] = useState(false)
  const {
    sessions,
    error,
    startSession,
    startSavedSession,
    reconnectSession,
    reconnectSavedSession,
    closeSession,
    cancelAutoReconnect,
  } = useSessionController(terminalSettings)
  const workspace = useWorkspaceController()
  const immersiveWorkspace = view === 'connections'
    && Object.values(workspace.runtime.sessionsByPane).some((sessionId) => sessions.some((session) => session.id === sessionId))

  useEffect(() => {
    if (!immersiveWorkspace) setChromeDrawerOpen(false)
  }, [immersiveWorkspace])

  useEffect(() => {
    if (!chromeDrawerOpen) return
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setChromeDrawerOpen(false)
    }
    window.addEventListener('keydown', closeOnEscape)
    return () => window.removeEventListener('keydown', closeOnEscape)
  }, [chromeDrawerOpen])

  const refreshAssets = async () => {
    try {
      setAssets(await listConnectionAssets())
      setAssetError(undefined)
    } catch (cause) {
      setAssetError(normalizeCommandError(cause).message)
    }
  }
  const runAssetAction = async (action: () => Promise<unknown>) => {
    try {
      await action()
      await refreshAssets()
    } catch (cause) {
      setAssetError(normalizeCommandError(cause).message)
    }
  }

  useEffect(() => {
    let disposed = false
    void healthCheck()
      .then((response) => {
        if (!disposed) setHealth(response)
      })
      .catch((cause) => {
        if (!disposed) setHealthError(normalizeCommandError(cause).message)
      })
    return () => {
      disposed = true
    }
  }, [])

  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return
    let disposed = false
    let timer: number | undefined
    const unlisteners: Array<() => void> = []
    void import('@tauri-apps/api/window').then(async ({ getCurrentWindow }) => {
      const appWindow = getCurrentWindow()
      const persist = () => {
        window.clearTimeout(timer)
        timer = window.setTimeout(async () => {
          const [position, size, maximized] = await Promise.all([appWindow.outerPosition(), appWindow.outerSize(), appWindow.isMaximized()])
          await saveWindowState({ x: position.x, y: position.y, width: size.width, height: size.height, maximized })
        }, 300)
      }
      const listeners = await Promise.all([appWindow.onMoved(persist), appWindow.onResized(persist)])
      if (disposed) listeners.forEach((dispose) => dispose()); else unlisteners.push(...listeners)
    })
    return () => { disposed = true; window.clearTimeout(timer); unlisteners.forEach((dispose) => dispose()) }
  }, [])

  useEffect(() => { void refreshAssets() }, [])

  useEffect(() => {
    void loadSettings().then((value) => setTerminalSettings(normalizeTerminalSettings(value))).catch((cause) => setSettingsError(normalizeCommandError(cause).message))
  }, [])

  const updateSettings = async (next: TerminalSettings) => {
    const previous = terminalSettings
    setTerminalSettings(next)
    try { await saveSettings(next); setSettingsError(undefined) }
    catch (cause) { setTerminalSettings(previous); setSettingsError(normalizeCommandError(cause).message) }
  }

  const requestClosePane = useCallback(async (tabId: string, paneId: string) => {
    const sessionId = workspace.runtime.sessionsByPane[paneId]
    if (sessionId) {
      const session = sessions.find((candidate) => candidate.id === sessionId)
      if (session && terminalSettings.confirmCloseSession && session.status === 'connected' && !window.confirm(`关闭“${session.title}”窗格？会话将断开。`)) return
      await closeSession(sessionId)
    }
    workspace.closePane(tabId, paneId)
  }, [closeSession, sessions, terminalSettings.confirmCloseSession, workspace])

  const requestCloseTab = useCallback(async (tabId: string) => {
    const tab = workspace.snapshot.tabs.find((candidate) => candidate.id === tabId)
    if (!tab) return
    const connected = leafNodes(tab.root)
      .map((pane) => workspace.runtime.sessionsByPane[pane.id])
      .map((sessionId) => sessions.find((session) => session.id === sessionId))
      .filter((session) => session?.status === 'connected')
    if (terminalSettings.confirmCloseSession && connected.length > 0 && !window.confirm(`关闭“${tab.title}”及其中 ${connected.length} 个活动会话？`)) return
    const sessionIds = workspace.closeTab(tabId)
    await Promise.all(sessionIds.map((sessionId) => closeSession(sessionId)))
  }, [closeSession, sessions, terminalSettings.confirmCloseSession, workspace])

  const splitWorkspace = useCallback((direction: 'horizontal' | 'vertical') => {
    try {
      workspace.splitActivePane(direction)
      setQuickSource(undefined)
      setDialogDraft({ ...initialConnectionDraft, timeoutSeconds: terminalSettings.connectionTimeoutSeconds })
      setConnectionDialogOpen(true)
    } catch (cause) {
      window.alert(normalizeCommandError(cause).message)
    }
  }, [terminalSettings.connectionTimeoutSeconds, workspace])

  useWorkspaceShortcuts({
    enabled: view === 'connections',
    dialogOpen: connectionDialogOpen,
    tabCount: workspace.snapshot.tabs.length,
    onCloseActivePane: () => { if (workspace.activeTab) void requestClosePane(workspace.activeTab.id, workspace.activeTab.activePaneId) },
    onCycleTab: () => {
      const index = workspace.snapshot.tabs.findIndex((tab) => tab.id === workspace.snapshot.activeTabId)
      const next = workspace.snapshot.tabs[(index + 1) % workspace.snapshot.tabs.length]
      if (next) workspace.activateTab(next.id)
    },
    onActivateTabNumber: (index) => { const tab = workspace.snapshot.tabs[index]; if (tab) workspace.activateTab(tab.id) },
    onSplit: splitWorkspace,
    onMovePane: (offset) => {
      const tab = workspace.activeTab
      if (!tab) return
      const panes = leafNodes(tab.root)
      const index = panes.findIndex((pane) => pane.id === tab.activePaneId)
      const next = panes[(index + offset + panes.length) % panes.length]
      if (next) workspace.activatePane(tab.id, next.id)
    },
  })

  const reconnectTarget = sessions.find((session) => session.id === reconnectSessionId)
  const closeConnectionDialog = () => {
    setConnectionDialogOpen(false)
    setAutoConnectSaved(false)
    setDialogDraft(undefined)
    setQuickSource(undefined)
    setReconnectSessionId(undefined)
  }
  const openReconnect = (sessionId: string) => {
    const session = sessions.find((candidate) => candidate.id === sessionId)
    if (!session || session.reconnecting) return
    cancelAutoReconnect(sessionId)
    setQuickSource(undefined)
    setReconnectSessionId(sessionId)
    setDialogDraft(session.reconnectSource.draft)
    setConnectionDialogOpen(true)
  }

  return (
    <main className={`app-shell${immersiveWorkspace ? ' immersive-workspace' : ''}${chromeDrawerOpen ? ' chrome-drawer-open' : ''}`}>
      {immersiveWorkspace && chromeDrawerOpen && <button className="chrome-drawer-backdrop" type="button" aria-label="关闭导航菜单" onClick={() => setChromeDrawerOpen(false)} />}
      <nav className="primary-nav" aria-label="主导航">
        <div className="brand" aria-label={t('appName')}>
          <span className="brand-mark"><span /><span /><span /></span>
          <span>{t('appName')}</span>
        </div>

        <div className="nav-items">
          <button
            className={view === 'connections' ? 'nav-item active' : 'nav-item'}
            type="button"
            onClick={() => setView('connections')}
            aria-current={view === 'connections' ? 'page' : undefined}
          >
            <Icon name="connection" />
            {t('connections')}
          </button>
          <button
            className={view === 'tunnels' ? 'nav-item active' : 'nav-item'}
            type="button"
            onClick={() => { setChromeDrawerOpen(false); setView('tunnels') }}
            aria-current={view === 'tunnels' ? 'page' : undefined}
          >
            <Icon name="tunnel" />
            隧道
          </button>
          <button
            className={view === 'settings' ? 'nav-item active' : 'nav-item'}
            type="button"
            onClick={() => { setChromeDrawerOpen(false); setView('settings') }}
            aria-current={view === 'settings' ? 'page' : undefined}
          >
            <Icon name="settings" />
            {t('settings')}
          </button>
        </div>

        <div className="nav-footer">
          <span className="phase-chip">{t('stageZeroLabel')}</span>
          <div className="health-row">
            <span className={`health-dot ${healthError ? 'error' : health ? 'ready' : ''}`} />
            <span>{healthError ?? (health ? t('healthReady') : t('healthChecking'))}</span>
          </div>
          {health?.appVersion === 'browser-preview' && (
            <span className="preview-label">{t('healthUnavailable')}</span>
          )}
        </div>
      </nav>

      <section className="application-area">
        {view === 'connections' ? (
          <>
            <ConnectionsPanel
              assets={assets}
              activeSessionTitles={new Set(sessions.map((session) => session.title))}
              error={assetError}
              onNewConnection={() => { setQuickSource(undefined); setDialogDraft({ ...initialConnectionDraft, timeoutSeconds: terminalSettings.connectionTimeoutSeconds }); setConnectionDialogOpen(true) }}
              onOpenConnection={(profile) => { setQuickSource(undefined); setDialogDraft(draftFromProfile(profile)); setConnectionDialogOpen(true) }}
              onConnectConnection={(profile) => { setQuickSource(undefined); setDialogDraft(draftFromProfile(profile)); setAutoConnectSaved(true); setConnectionDialogOpen(true) }}
              onQuickConnection={(draft, source) => { setQuickSource(source); setDialogDraft({ ...draft, timeoutSeconds: terminalSettings.connectionTimeoutSeconds }); setConnectionDialogOpen(true) }}
              onCopy={(id) => runAssetAction(() => copyConnectionProfile(id))}
              onDelete={async (profile) => {
                if (window.confirm(`删除连接“${profile.name}”？已建立的会话不会关闭，私钥文件不会被删除。`)) {
                  await runAssetAction(() => deleteConnectionProfile(profile.id))
                }
              }}
              onCreateGroup={(name) => runAssetAction(() => saveConnectionGroup(name))}
              onRenameGroup={(id, name) => runAssetAction(() => saveConnectionGroup(name, id))}
              onDeleteGroup={async (id, name) => {
                if (window.confirm(`删除分组“${name}”？其中连接将移入默认分组。`)) {
                  await runAssetAction(() => deleteConnectionGroup(id))
                }
              }}
            />
            <WorkspaceView
              tabs={workspace.snapshot.tabs}
              activeTabId={workspace.snapshot.activeTabId}
              sessionsByPane={workspace.runtime.sessionsByPane}
              sessions={sessions}
              assets={assets}
              recentlyClosedCount={workspace.snapshot.recentlyClosed.length}
              settings={terminalSettings}
              error={error ?? workspace.error}
              warning={workspace.warning}
              onNewConnection={() => { setQuickSource(undefined); setDialogDraft({ ...initialConnectionDraft, timeoutSeconds: terminalSettings.connectionTimeoutSeconds }); setConnectionDialogOpen(true) }}
              onActivateTab={workspace.activateTab}
              onActivatePane={workspace.activatePane}
              onSplit={splitWorkspace}
              onClosePane={(tabId, paneId) => { void requestClosePane(tabId, paneId) }}
              onCloseTab={(tabId) => { void requestCloseTab(tabId) }}
              onResizeSplit={workspace.resizeSplit}
              onReorderTab={workspace.reorderTab}
              onRestorePane={(tabId, paneId, reference) => {
                const profile = assets?.connections.find((candidate) => candidate.id === reference.connectionId)
                if (!profile) return
                workspace.activatePane(tabId, paneId); setQuickSource(undefined); setDialogDraft(draftFromProfile(profile)); setConnectionDialogOpen(true)
              }}
              onDuplicateConnection={(reference) => {
                const profile = assets?.connections.find((candidate) => candidate.id === reference.connectionId)
                if (!profile) return
                workspace.createTab(reference.title ?? profile.name, reference); setQuickSource(undefined); setDialogDraft(draftFromProfile(profile)); setConnectionDialogOpen(true)
              }}
              onRestoreRecentlyClosed={() => workspace.restoreRecentlyClosed()}
              onApplyTemplate={workspace.applyPaneTemplate}
              onReconnectSession={openReconnect}
              onCancelAutoReconnect={cancelAutoReconnect}
              onOpenNavigation={() => setChromeDrawerOpen(true)}
            />
          </>
        ) : view === 'tunnels' ? (
          <TunnelsView assets={assets} sessions={sessions} onAssetsChanged={refreshAssets} />
        ) : (
          <SettingsView currentVersion={health?.appVersion ?? '—'} settings={terminalSettings} assets={assets} error={settingsError} onAssetsChanged={refreshAssets} onChange={(value) => void updateSettings(value)} />
        )}
      </section>
      <ConnectionDialog
        open={connectionDialogOpen}
        autoConnect={autoConnectSaved}
        reconnecting={Boolean(reconnectTarget)}
        keepalive={{
          enabled: terminalSettings.keepaliveEnabled,
          seconds: terminalSettings.keepaliveSeconds,
        }}
        initialDraft={dialogDraft}
        groups={assets?.groups}
        connections={assets?.connections}
        onClose={closeConnectionDialog}
        onEditRequested={() => setAutoConnectSaved(false)}
        onSave={quickSource || reconnectTarget ? undefined : async (request: SaveConnectionRequest) => { await saveConnectionProfile(request); await refreshAssets() }}
        onConnect={async (
          operationId: string,
          request: ConnectionRequest,
          approval: HostKeyApproval,
        ) => {
          if (reconnectTarget) {
            await reconnectSession(reconnectTarget.id, operationId, request, approval)
          } else {
            const session = await startSession(operationId, request, approval, toReconnectDraft(request))
            workspace.attachSession(session)
            if (quickSource) await recordRecentTarget(quickSource)
          }
        }}
        onConnectSaved={async (operationId, connectionId, temporarySecret, approval) => {
          if (reconnectTarget) {
            await reconnectSavedSession(
              reconnectTarget.id,
              operationId,
              connectionId,
              temporarySecret,
              approval,
              {
                enabled: terminalSettings.keepaliveEnabled,
                seconds: terminalSettings.keepaliveSeconds,
              },
            )
          } else {
            const profile = assets?.connections.find((candidate) => candidate.id === connectionId)
            if (!profile) throw new Error('连接配置不存在，请刷新后重试')
            const session = await startSavedSession(
              operationId,
              connectionId,
              temporarySecret,
              approval,
              toReconnectDraft(draftFromProfile(profile)),
              {
                enabled: terminalSettings.keepaliveEnabled,
                seconds: terminalSettings.keepaliveSeconds,
              },
            )
            const reference: RestorableSessionRef = {
              connectionId,
              title: profile.name,
              reconnect: {
                enabled: terminalSettings.autoReconnectEnabled,
                maxAttempts: terminalSettings.autoReconnectMaxAttempts,
                baseDelaySeconds: terminalSettings.autoReconnectBaseDelaySeconds,
              },
            }
            workspace.attachSession(session, reference)
          }
          await refreshAssets()
        }}
      />
      <UpdateStartupCheck currentVersion={health?.appVersion ?? '—'} settings={terminalSettings} onChange={(value) => void updateSettings(value)} />
    </main>
  )
}

interface ConnectionsPanelProps {
  assets?: ConnectionAssetSnapshot
  activeSessionTitles: Set<string>
  error?: string
  onNewConnection: () => void
  onOpenConnection: (profile: ConnectionProfile) => void
  onConnectConnection: (profile: ConnectionProfile) => void
  onQuickConnection: (draft: ConnectionDraft, source: string) => void
  onCopy: (id: string) => Promise<void>
  onDelete: (profile: ConnectionProfile) => Promise<void>
  onCreateGroup: (name: string) => Promise<void>
  onRenameGroup: (id: string, name: string) => Promise<void>
  onDeleteGroup: (id: string, name: string) => Promise<void>
}

function ConnectionsPanel({ assets, activeSessionTitles, error, onNewConnection, onOpenConnection, onConnectConnection, onQuickConnection, onCopy, onDelete, onCreateGroup, onRenameGroup, onDeleteGroup }: ConnectionsPanelProps) {
  const [query, setQuery] = useState('')
  const [quickTarget, setQuickTarget] = useState('')
  const [quickError, setQuickError] = useState<string>()
  const [groupName, setGroupName] = useState('')
  const [selectedId, setSelectedId] = useState<string>()
  const filteredIds = new Set(filterConnections(assets?.connections ?? [], query).map((profile) => profile.id))
  const openQuick = () => {
    try {
      const parsed = parseQuickTarget(quickTarget)
      setQuickError(undefined)
      onQuickConnection({ ...initialConnectionDraft, ...parsed, name: parsed.host }, quickTarget)
    } catch (cause) {
      setQuickError(cause instanceof Error ? cause.message : String(cause))
    }
  }
  return (
    <aside className="connections-panel" aria-label={t('connectionCenter')}>
      <header className="panel-header">
        <div>
          <span className="eyebrow">SSH</span>
          <h1>{t('connectionCenter')}</h1>
        </div>
        <button className="icon-button" type="button" onClick={onNewConnection} aria-label={t('newConnection')} title={t('newConnection')}>
          <Icon name="plus" />
        </button>
      </header>

      <label className="search-field">
        <Icon name="search" />
        <input type="search" placeholder={t('searchConnections')} value={query} onChange={(event) => setQuery(event.target.value)} aria-label={t('searchConnections')} />
        <kbd>⌘ K</kbd>
      </label>

      {error && <div className="inline-error" role="alert">{error}</div>}
      <div className="group-create">
        <input value={groupName} onChange={(event) => setGroupName(event.target.value)} placeholder="新建分组" maxLength={64} />
        <button type="button" onClick={() => { if (groupName.trim()) { void onCreateGroup(groupName.trim()); setGroupName('') } }}><Icon name="plus" /></button>
      </div>

      {assets?.groups.map((group) => {
        const profiles = assets.connections.filter((profile) => profile.groupId === group.id && filteredIds.has(profile.id))
        if (query.trim() && profiles.length === 0) return null
        return <section className="connection-group" key={group.id}>
          <div className="group-heading">
            <span><Icon name="chevron" />{group.name}</span>
            <span className="group-tools"><span className="count-badge">{profiles.length}</span>{group.id !== assets.defaultGroupId && <><button type="button" aria-label={`重命名${group.name}`} onClick={() => { const name = window.prompt('新的分组名称', group.name); if (name?.trim()) void onRenameGroup(group.id, name.trim()) }}>✎</button><button type="button" aria-label={`删除${group.name}`} onClick={() => void onDeleteGroup(group.id, group.name)}>×</button></>}</span>
          </div>
          {profiles.map((profile) => <article className={selectedId === profile.id ? 'connection-list-item selected' : 'connection-list-item'} key={profile.id} onDoubleClick={() => onConnectConnection(profile)}>
            <span className="connection-list-icon"><Icon name="server" /></span>
            <button className="connection-main" type="button" onClick={() => setSelectedId(profile.id)}><strong><span className={`status-dot ${activeSessionTitles.has(profile.name) ? 'online' : ''}`} />{profile.name}</strong><span>{profile.username}@{profile.host}:{profile.port}</span></button>
            <div className="connection-actions" onDoubleClick={(event) => event.stopPropagation()}><button type="button" onClick={() => onOpenConnection(profile)} aria-label={`编辑${profile.name}`}>✎</button><button type="button" onClick={() => void onCopy(profile.id)} aria-label={`复制${profile.name}`}>⧉</button><button type="button" onClick={() => void onDelete(profile)} aria-label={`删除${profile.name}`}>×</button></div>
          </article>)}
        </section>
      })}

      {(!assets || assets.connections.length === 0) && <div className="empty-list">
        <div className="empty-icon"><Icon name="server" /></div>
        <h2>{t('noConnections')}</h2>
        <p>{t('noConnectionsHint')}</p>
      </div>}

      <div className="prototype-card connection-entry">
        <div className="prototype-icon"><Icon name="connection" /></div>
        <div>
          <strong>快速连接</strong>
          <span>输入 user@host 或 user@host:port，不保存连接配置。</span>
        </div>
        <input className="quick-target" value={quickTarget} onChange={(event) => setQuickTarget(event.target.value)} placeholder="user@host:22" aria-label="快速连接目标" />
        {quickError && <span className="quick-error">{quickError}</span>}
        <button type="button" onClick={openQuick}>继续</button>
      </div>
    </aside>
  )
}

function SettingsView({ currentVersion, settings, assets, error, onChange, onAssetsChanged }: { currentVersion: string; settings: TerminalSettings; assets?: ConnectionAssetSnapshot; error?: string; onChange: (settings: TerminalSettings) => void; onAssetsChanged: () => Promise<void> }) {
  const [section, setSection] = useState<'general' | 'terminal' | 'security' | 'updates' | 'logs'>('terminal')
  const [hostKeys, setHostKeys] = useState<Awaited<ReturnType<typeof listHostKeys>>>([])
  const [message, setMessage] = useState<string>()
  const [logPath, setLogPath] = useState('')
  const update = <Key extends keyof TerminalSettings>(key: Key, value: TerminalSettings[Key]) => {
    onChange(normalizeTerminalSettings({ ...settings, [key]: value }))
  }
  useEffect(() => { if (section === 'security') void listHostKeys().then(setHostKeys); if (section === 'logs') void diagnosticsPath().then(setLogPath) }, [section])
  const exportAssets = async () => { const path = await save({ defaultPath: 'terminalt-connections.json', filters: [{ name: 'JSON', extensions: ['json'] }] }); if (!path) return; const result = await exportConnectionAssets(path); setMessage(`已导出 ${result.connections} 个连接、${result.groups} 个分组到 ${result.path}`) }
  const importAssets = async () => { const path = await open({ multiple: false, filters: [{ name: 'JSON', extensions: ['json'] }] }); if (!path) return; const result = await importConnectionAssets(path); await onAssetsChanged(); setMessage(`已导入 ${result.connections} 个连接；重名 ${result.duplicateNames}，重建 ID ${result.regeneratedIds}`) }
  return (
    <section className="settings-layout">
      <aside className="settings-sidebar">
        <header className="panel-header">
          <div><span className="eyebrow">PREFERENCES</span><h1>{t('settings')}</h1></div>
        </header>
        <button className={section === 'general' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('general')}><Icon name="settings" />通用与连接</button>
        <button className={section === 'terminal' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('terminal')}><Icon name="terminal" />{t('terminalSettings')}</button>
        <button className={section === 'security' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('security')}><Icon name="shield" />安全与数据</button>
        <button className={section === 'updates' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('updates')}><Icon name="server" />安全更新</button>
        <button className={section === 'logs' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('logs')}><Icon name="server" />诊断日志</button>
      </aside>
      <div className="settings-content">
        {error && <div className="settings-error" role="alert">{error}</div>}
        {message && <div className="settings-message">{message}</div>}
        {section === 'terminal' && <>
        <header>
          <span className="eyebrow">TERMINAL</span>
          <h2>终端显示与会话</h2>
          <p>修改会立即应用到所有已打开终端，并同步更新远端 PTY 尺寸。</p>
        </header>
        <div className="settings-card">
          <SettingControl label="字体族" hint="优先使用已安装的等宽字体"><input value={settings.fontFamily} onChange={(event) => update('fontFamily', event.target.value)} /></SettingControl>
          <SettingControl label="字号" hint="10～32 px"><input type="number" min="10" max="32" value={settings.fontSize} onChange={(event) => update('fontSize', Number(event.target.value))} /></SettingControl>
          <SettingControl label="行高" hint="1.0～2.0"><input type="number" min="1" max="2" step="0.1" value={settings.lineHeight} onChange={(event) => update('lineHeight', Number(event.target.value))} /></SettingControl>
          <SettingControl label="终端主题" hint="内置浅色与深色主题"><select value={settings.theme} onChange={(event) => update('theme', event.target.value as TerminalSettings['theme'])}><option value="dark">深色</option><option value="light">浅色</option></select></SettingControl>
          <SettingControl label="光标形状" hint="块、竖线或下划线"><select value={settings.cursorStyle} onChange={(event) => update('cursorStyle', event.target.value as TerminalSettings['cursorStyle'])}><option value="block">块</option><option value="bar">竖线</option><option value="underline">下划线</option></select></SettingControl>
          <SettingControl label="光标闪烁" hint="应用到全部会话"><input type="checkbox" checked={settings.cursorBlink} onChange={(event) => update('cursorBlink', event.target.checked)} /></SettingControl>
          <SettingControl label="滚动缓冲" hint="1,000～100,000 行"><input type="number" min="1000" max="100000" step="1000" value={settings.scrollback} onChange={(event) => update('scrollback', Number(event.target.value))} /></SettingControl>
        </div>
        <div className={`terminal-settings-preview terminal-theme-${settings.theme}`} style={{ fontFamily: settings.fontFamily, fontSize: settings.fontSize, lineHeight: settings.lineHeight }}><span>terminalt@preview</span> $ echo "设置预览"<br /><strong>设置预览</strong><i className={`preview-cursor ${settings.cursorBlink ? 'blink' : ''}`} /></div>
        <div className="architecture-note">
          <Icon name="server" />
          <div>
            <strong>设置已自动保存</strong>
            <span>终端设置保存在本机，不包含服务器或凭据信息。</span>
          </div>
        </div>
        </>}
        {section === 'general' && <><header><span className="eyebrow">GENERAL</span><h2>通用与连接行为</h2><p>连接参数在新会话和手动重连时生效。</p></header><div className="settings-card">
          <SettingControl label="关闭会话确认" hint="连接中的标签关闭前提示"><input type="checkbox" checked={settings.confirmCloseSession} onChange={(event) => update('confirmCloseSession', event.target.checked)} /></SettingControl>
          <SettingControl label="连接超时" hint="5～60 秒，新会话生效"><input type="number" min="5" max="60" value={settings.connectionTimeoutSeconds} onChange={(event) => update('connectionTimeoutSeconds', Number(event.target.value))} /></SettingControl>
          <SettingControl label="SSH Keepalive" hint="新会话和手动重连时生效"><input type="checkbox" checked={settings.keepaliveEnabled} onChange={(event) => update('keepaliveEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label="Keepalive 间隔" hint="5～300 秒"><input type="number" min="5" max="300" disabled={!settings.keepaliveEnabled} value={settings.keepaliveSeconds} onChange={(event) => update('keepaliveSeconds', Number(event.target.value))} /></SettingControl>
          <SettingControl label="自动重连" hint="仅对已保存连接的可重试意外断线生效，默认关闭"><input type="checkbox" checked={settings.autoReconnectEnabled} onChange={(event) => update('autoReconnectEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label="最大重连次数" hint="1～10 次，达到上限后转为手动处理"><input type="number" min="1" max="10" disabled={!settings.autoReconnectEnabled} value={settings.autoReconnectMaxAttempts} onChange={(event) => update('autoReconnectMaxAttempts', Number(event.target.value))} /></SettingControl>
          <SettingControl label="重连基础退避" hint="1～30 秒，按 1×、2×、4× 指数增长"><input type="number" min="1" max="30" disabled={!settings.autoReconnectEnabled} value={settings.autoReconnectBaseDelaySeconds} onChange={(event) => update('autoReconnectBaseDelaySeconds', Number(event.target.value))} /></SettingControl>
          <SettingControl label="默认下载目录" hint="目录必须存在并可写"><div className="path-setting"><input readOnly value={settings.defaultDownloadDirectory} /><button type="button" onClick={async () => { const path = await open({ directory: true, multiple: false, defaultPath: settings.defaultDownloadDirectory }); if (path) update('defaultDownloadDirectory', path) }}>选择</button></div></SettingControl>
        </div></>}
        {section === 'security' && <><header><span className="eyebrow">SECURITY & DATA</span><h2>历史、主机指纹与数据迁移</h2><p>导出不包含密码、口令、私钥内容或凭据引用。</p></header><div className="settings-card settings-actions-card">
          <button type="button" onClick={() => void exportAssets()}>导出连接配置</button><button type="button" onClick={() => void importAssets()}>导入连接配置</button>
          <button type="button" onClick={() => { if (window.confirm('清除全部快速连接历史？')) void clearRecentTargets().then(onAssetsChanged) }}>清除最近历史（{assets?.recentTargets.length ?? 0}）</button>
          <button className="danger" type="button" onClick={() => { if (window.confirm('清除全部主机指纹？下次连接将重新确认服务器身份。')) void clearHostKeys().then(() => setHostKeys([])) }}>清除全部指纹</button>
        </div><div className="settings-records">{hostKeys.map((record) => <div key={`${record.host}:${record.port}`}><strong>{record.host}:{record.port}</strong><span>{record.algorithm} · {record.fingerprintSha256} · {new Date(record.trustedAt).toLocaleString()}</span><button type="button" onClick={() => void deleteHostKey(record.host, record.port).then(() => listHostKeys().then(setHostKeys))}>删除</button></div>)}</div></>}
        {section === 'updates' && <UpdateSettings currentVersion={currentVersion} settings={settings} onChange={onChange} />}
        {section === 'logs' && <><header><span className="eyebrow">DIAGNOSTICS</span><h2>诊断日志</h2><p>保留 7 天、最多 10 MB；不记录终端正文、密码或私钥内容。</p></header><div className="settings-card settings-actions-card"><span className="log-path">{logPath}</span><button type="button" onClick={() => void navigator.clipboard.writeText(logPath)}>复制日志位置</button><button type="button" onClick={async () => { const path = await save({ defaultPath: 'terminalt-diagnostics.log' }); if (path) setMessage(`已导出 ${(await exportDiagnostics(path)).files} 个日志文件`) }}>导出脱敏日志</button><button className="danger" type="button" onClick={() => { if (window.confirm('清除全部本地诊断日志？')) void clearDiagnostics().then(() => setMessage('诊断日志已清除')) }}>清除日志</button></div></>}
      </div>
    </section>
  )
}

function SettingControl({ label, hint, children }: { label: string; hint: string; children: ReactNode }) {
  return (
    <div className="setting-row">
      <span className="setting-icon"><Icon name="terminal" /></span>
      <div><strong>{label}</strong><span>{hint}</span></div>
      <div className="setting-control">{children}</div>
    </div>
  )
}

function readTerminalSettings(): TerminalSettings {
  return normalizeTerminalSettings(null)
}


export default App
