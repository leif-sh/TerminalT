import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { open, save } from '@tauri-apps/plugin-dialog'
import './App.css'
import { Icon } from './components/Icon'
import { DropdownMenu, MenuDivider, MenuItem, MenuSection } from './components/DropdownMenu'
import { useDialog } from './components/dialogContext'
import { useSessionController } from './features/sessions/useSessionController'
import { WorkspaceView } from './features/workspace/WorkspaceView'
import { useWorkspaceController } from './features/workspace/useWorkspaceController'
import { useWorkspaceShortcuts } from './features/workspace/useWorkspaceShortcuts'
import { CommandPalette } from './features/command-palette/CommandPalette'
import type { PaletteItem } from './features/command-palette/search'
import { ConnectionDialog } from './features/connections/ConnectionDialog'
import { IdentityManagerModal } from './features/connections/IdentityManagerModal'
import { SshConfigImportModal } from './features/connections/SshConfigImportModal'
import { SshKeyManagerModal } from './features/connections/SshKeyManagerModal'
import { SerialConnectModal } from './features/serial/SerialConnectModal'
import { ContainerQuickModal } from './features/containers/ContainerQuickModal'
import { TunnelsView } from './features/tunnels/TunnelsView'
import { UpdateSettings, UpdateStartupCheck } from './features/updates/UpdateSettings'
import { LocalProfilesSettings } from './features/local/LocalProfilesSettings'
import { CastPlayerModal } from './features/terminal/CastPlayerModal'
import type { ConnectionAssetSnapshot, ConnectionDraft, ConnectionProfile, ConnectionRequest, GroupTreeNode, HostKeyApproval, SaveConnectionRequest } from './domain/connection/types'
import { ENVIRONMENT_TAG_META, buildGroupTree, draftFromProfile, filterConnections, flattenGroupOptions, initialConnectionDraft, parseQuickTarget, toReconnectDraft } from './domain/connection/types'
import { formatShellKindBadge, resolveDefaultLocalTarget, type DetectedLocalShell, type LocalProfileSnapshot } from './domain/local/types'
import { renderQuickCommand, type QuickCommandSnapshot } from './domain/operations/types'
import {
  clearDiagnostics, clearHostKeys, clearRecentTargets, copyConnectionProfile, deleteConnectionGroup, deleteConnectionProfile,
  deleteConnectionsBatch, deleteHostKey, detectLocalShells, detachWorkspaceTab, diagnosticsPath, exportConnectionAssets, exportDiagnostics, getFullscreen, healthCheck, importConnectionAssets,
  inspectSavedSshHostKey, listConnectionAssets, listHostKeys, listLocalProfiles, listenToTrayAction, listenToWorkspaceMergeTab, loadQuickCommands, loadSettings, mergeDetachedTab, moveConnectionsToGroup, normalizeCommandError, recordRecentTarget,
  saveConnectionGroup, saveConnectionProfile, saveSettings, takeDetachedTabPayload, toggleConnectionFavorite, toggleFullscreen, type DetachedSessionTransfer, type HealthResponse,
  saveWindowState, writeSession,
} from './lib/ipc'
import { setLocale, t, useI18n, type AppLocale } from './lib/i18n'
import { validateHighlightRule } from './domain/terminal/highlights'
import { normalizeCustomTheme, normalizeTerminalSettings, resolveTerminalTheme, terminalThemeOptions, type CustomTerminalTheme, type TerminalHighlightRule, type TerminalSettings } from './domain/terminal/settings'
import { defaultShortcutBindings, formatKeyboardEventToShortcut, getShortcutActionMeta, normalizeShortcut, RESERVED_SHELL_SHORTCUTS, validateShortcutBindings, type ShortcutAction, type ShortcutBindings } from './domain/terminal/shortcuts'
import type { RestorableSessionRef, WorkspaceTab } from './domain/workspace/types'
import { leafNodes } from './domain/workspace/types'

type View = 'connections' | 'tunnels' | 'settings'

function readDetachedWindowLabel(): string | undefined {
  const param = new URLSearchParams(window.location.search).get('window')
  return param && param.startsWith('detached-') ? param : undefined
}

function App() {
  const detachedWindowLabel = useMemo(readDetachedWindowLabel, [])
  const isDetachedWindow = Boolean(detachedWindowLabel)
  const { locale, t: tr } = useI18n()
  const dialog = useDialog()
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
  const [commandPaletteOpen, setCommandPaletteOpen] = useState(false)
  const [identityModalOpen, setIdentityModalOpen] = useState(false)
  const [sshKeyModalOpen, setSshKeyModalOpen] = useState(false)
  const [sshConfigImportOpen, setSshConfigImportOpen] = useState(false)
  const [serialModalOpen, setSerialModalOpen] = useState(false)
  const [containerModalOpen, setContainerModalOpen] = useState(false)
  const [operationsOpen, setOperationsOpen] = useState(false)
  const [castPlayerState, setCastPlayerState] = useState<{ open: boolean; path?: string }>({ open: false })
  const [sftpToggleSignal, setSftpToggleSignal] = useState(0)
  const [zoomToggleSignal, setZoomToggleSignal] = useState(0)
  const [fullscreen, setFullscreen] = useState(false)
  const [quickCommands, setQuickCommands] = useState<QuickCommandSnapshot>({ schemaVersion: 1, groups: [], commands: [] })
  const [detectedLocalShells, setDetectedLocalShells] = useState<DetectedLocalShell[]>([])
  const [localProfiles, setLocalProfiles] = useState<LocalProfileSnapshot>({ schemaVersion: 1, profiles: [] })
  const [settingsSectionRequest, setSettingsSectionRequest] = useState<'general' | 'terminal' | 'local' | 'shortcuts' | 'security' | 'updates' | 'logs'>()
  const {
    sessions,
    error,
    startSession,
    startSavedSession,
    startLocalSession,
    startSerialSession,
    startContainerSession,
    restartLocalSession,
    reconnectSession,
    reconnectSavedSession,
    closeSession,
    cancelAutoReconnect,
    adoptDetachedSessions,
    releaseSessionLocally,
  } = useSessionController(terminalSettings)
  const workspace = useWorkspaceController({ detachedMode: isDetachedWindow })
  const workspaceRef = useRef(workspace)
  workspaceRef.current = workspace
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
    setLocale(terminalSettings.language)
  }, [terminalSettings.language])

  useEffect(() => {
    if (!detachedWindowLabel) return
    let disposed = false
    void takeDetachedTabPayload(detachedWindowLabel).then((payload) => {
      if (disposed || !payload) return
      const tab = payload.tabJson as WorkspaceTab
      adoptDetachedSessions(payload.sessions)
      const sessionsByPane: Record<string, string> = {}
      for (const item of payload.sessions) {
        sessionsByPane[item.paneId] = item.sessionId
      }
      workspaceRef.current.adoptTab(tab, sessionsByPane)
    }).catch(() => undefined)
    return () => { disposed = true }
  }, [adoptDetachedSessions, detachedWindowLabel])

  useEffect(() => {
    if (isDetachedWindow) return
    let disposed = false
    let unlistenMerge: (() => void) | undefined
    let unlistenTray: (() => void) | undefined
    void listenToWorkspaceMergeTab((payload) => {
      if (disposed) return
      const tab = payload.tabJson as WorkspaceTab
      adoptDetachedSessions(payload.sessions)
      const sessionsByPane: Record<string, string> = {}
      for (const item of payload.sessions) {
        sessionsByPane[item.paneId] = item.sessionId
      }
      setView('connections')
      workspaceRef.current.adoptTab(tab, sessionsByPane)
    }).then((cleanup) => { if (disposed) cleanup(); else unlistenMerge = cleanup })
    void listenToTrayAction((payload) => {
      if (disposed) return
      if (payload.kind === 'open-local') {
        void startLocalSession({ columns: 100, rows: 30 }).then((session) => {
          setView('connections')
          workspaceRef.current.attachSession(session)
        }).catch(() => undefined)
      } else if (payload.kind === 'open-connection' && payload.targetId) {
        void listConnectionAssets().then((snapshot) => {
          const found = snapshot.connections.find((c) => c.id === payload.targetId)
          if (!found) return
          setView('connections')
          setQuickSource(undefined)
          setDialogDraft(draftFromProfile(found))
          setAutoConnectSaved(true)
          setConnectionDialogOpen(true)
        }).catch(() => undefined)
      }
    }).then((cleanup) => { if (disposed) cleanup(); else unlistenTray = cleanup })
    return () => { disposed = true; unlistenMerge?.(); unlistenTray?.() }
  }, [adoptDetachedSessions, isDetachedWindow, startLocalSession])

  useEffect(() => {
    if (isDetachedWindow) return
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
  }, [isDetachedWindow])

  const refreshDetectedShells = useCallback(async () => {
    try {
      setDetectedLocalShells(await detectLocalShells())
    } catch {
      // keep previous shell list if probe fails
    }
  }, [])

  useEffect(() => { void refreshAssets() }, [])

  useEffect(() => {
    void loadSettings().then((value) => setTerminalSettings(normalizeTerminalSettings(value))).catch((cause) => setSettingsError(normalizeCommandError(cause).message))
    void loadQuickCommands().then(setQuickCommands).catch(() => undefined)
    void refreshDetectedShells()
    void listLocalProfiles().then(setLocalProfiles).catch(() => undefined)
  }, [refreshDetectedShells])

  useEffect(() => {
    if (commandPaletteOpen) {
      void loadQuickCommands().then(setQuickCommands).catch(() => undefined)
    }
  }, [commandPaletteOpen])

  useEffect(() => {
    void getFullscreen(detachedWindowLabel).then(setFullscreen).catch(() => undefined)
  }, [detachedWindowLabel])

  const updateSettings = useCallback(async (next: TerminalSettings) => {
    const previous = terminalSettings
    setTerminalSettings(next)
    setLocale(next.language)
    try { await saveSettings(next); setSettingsError(undefined) }
    catch (cause) { setTerminalSettings(previous); setLocale(previous.language); setSettingsError(normalizeCommandError(cause).message) }
  }, [terminalSettings])

  const handleToggleFullscreen = useCallback(() => {
    void toggleFullscreen(detachedWindowLabel)
      .then(setFullscreen)
      .catch((cause) => {
        void dialog.alert({ title: tr('fullscreenMode'), message: normalizeCommandError(cause).message })
      })
  }, [detachedWindowLabel, dialog, tr])

  const openSerialSession = useCallback(async (request: Parameters<typeof startSerialSession>[0]) => {
    const session = await startSerialSession(request)
    const reference: RestorableSessionRef | undefined = request.profileId
      ? {
          backendType: 'serial',
          serialProfileId: request.profileId,
          title: session.title,
          reconnect: { enabled: false, maxAttempts: 3, baseDelaySeconds: 2 },
        }
      : undefined
    setView('connections')
    workspace.attachSession(session, reference)
  }, [startSerialSession, workspace])

  const openContainerSession = useCallback(async (request: Parameters<typeof startContainerSession>[0]) => {
    const session = await startContainerSession(request)
    setView('connections')
    workspace.attachSession(session)
  }, [startContainerSession, workspace])

  const buildDetachedTransfers = useCallback((tab: WorkspaceTab): DetachedSessionTransfer[] => {
    const transfers: DetachedSessionTransfer[] = []
    for (const leaf of leafNodes(tab.root)) {
      const sid = workspace.runtime.sessionsByPane[leaf.id]
      const session = sessions.find((s) => s.id === sid)
      if (!session) continue
      transfers.push({
        paneId: leaf.id,
        sessionId: session.id,
        title: session.title,
        backend: session.backend ?? 'ssh',
        status: session.status,
        startedAt: session.startedAt,
        reconnectSourceJson: session.reconnectSource,
      })
    }
    return transfers
  }, [sessions, workspace.runtime.sessionsByPane])

  const handleDetachTab = useCallback(async (tabId: string) => {
    if (isDetachedWindow) return
    const tab = workspace.snapshot.tabs.find((candidate) => candidate.id === tabId)
    if (!tab) return
    const transfers = buildDetachedTransfers(tab)
    try {
      await detachWorkspaceTab({ tabJson: tab, title: tab.title, sessions: transfers })
      const removedIds = workspace.removeTabWithoutClosing(tabId)
      removedIds.forEach((sid) => releaseSessionLocally(sid))
    } catch (cause) {
      void dialog.alert({ title: tr('detachTab'), message: normalizeCommandError(cause).message })
    }
  }, [buildDetachedTransfers, dialog, isDetachedWindow, releaseSessionLocally, tr, workspace])

  const handleMergeToMain = useCallback(async () => {
    if (!detachedWindowLabel || !workspace.activeTab) return
    const tab = workspace.activeTab
    const transfers = buildDetachedTransfers(tab)
    try {
      await mergeDetachedTab({
        windowLabel: detachedWindowLabel,
        tabJson: tab,
        sessions: transfers,
      })
      transfers.forEach((item) => releaseSessionLocally(item.sessionId))
    } catch (cause) {
      void dialog.alert({ title: tr('mergeToMain'), message: normalizeCommandError(cause).message })
    }
  }, [buildDetachedTransfers, detachedWindowLabel, dialog, releaseSessionLocally, tr, workspace.activeTab])

  const openLocalSession = useCallback(async (profileId?: string, title?: string) => {
    try {
      const target = profileId
        ? undefined
        : resolveDefaultLocalTarget(detectedLocalShells, localProfiles)
      const effectiveProfileId = profileId ?? target?.id
      const effectiveTitle = title ?? target?.name
      const session = await startLocalSession({
        profileId: effectiveProfileId,
        title: effectiveTitle,
        columns: 100,
        rows: 30,
      })
      const reference: RestorableSessionRef | undefined = effectiveProfileId
        ? {
            backendType: 'localPty',
            localProfileId: effectiveProfileId,
            title: session.title,
            reconnect: { enabled: false, maxAttempts: 3, baseDelaySeconds: 2 },
          }
        : undefined
      setView('connections')
      workspace.attachSession(session, reference)
    } catch (cause) {
      const cmdErr = normalizeCommandError(cause)
      void dialog.alert({ title: '无法启动本地终端', message: `${cmdErr.message} (${cmdErr.code})` })
    }
  }, [detectedLocalShells, dialog, localProfiles, startLocalSession, workspace])

  const requestClosePane = useCallback(async (tabId: string, paneId: string) => {
    const sessionId = workspace.runtime.sessionsByPane[paneId]
    if (sessionId) {
      const session = sessions.find((candidate) => candidate.id === sessionId)
      if (session && terminalSettings.confirmCloseSession && session.status === 'connected') {
        const confirmed = await dialog.confirm({
          title: `关闭“${session.title}”窗格`,
          message: session.backend === 'localPty'
            ? '当前窗格存在运行中的本地终端，关闭后将终止对应 Shell 进程树。'
            : '当前窗格存在活动 SSH 会话，关闭后将断开远端连接。',
          confirmLabel: '关闭窗格',
          danger: true,
        })
        if (!confirmed) return
      }
      await closeSession(sessionId)
    }
    workspace.closePane(tabId, paneId)
  }, [closeSession, dialog, sessions, terminalSettings.confirmCloseSession, workspace])

  const requestCloseTab = useCallback(async (tabId: string) => {
    const tab = workspace.snapshot.tabs.find((candidate) => candidate.id === tabId)
    if (!tab) return
    const connected = leafNodes(tab.root)
      .map((pane) => workspace.runtime.sessionsByPane[pane.id])
      .map((sessionId) => sessions.find((session) => session.id === sessionId))
      .filter((session) => session?.status === 'connected')
    if (terminalSettings.confirmCloseSession && connected.length > 0) {
      const confirmed = await dialog.confirm({
        title: `关闭“${tab.title}”标签`,
        message: `该标签内包含 ${connected.length} 个活动会话，关闭后将全部终止/断开。`,
        confirmLabel: '关闭标签',
        danger: true,
      })
      if (!confirmed) return
    }
    const sessionIds = workspace.closeTab(tabId)
    await Promise.all(sessionIds.map((sessionId) => closeSession(sessionId)))
  }, [closeSession, dialog, sessions, terminalSettings.confirmCloseSession, workspace])

  const splitWorkspace = useCallback((direction: 'horizontal' | 'vertical') => {
    try {
      workspace.splitActivePane(direction)
    } catch (cause) {
      void dialog.alert({ title: '无法拆分窗格', message: normalizeCommandError(cause).message })
    }
  }, [dialog, workspace])

  useWorkspaceShortcuts({
    enabled: view === 'connections',
    dialogOpen: connectionDialogOpen || commandPaletteOpen || identityModalOpen || sshKeyModalOpen || sshConfigImportOpen || serialModalOpen || containerModalOpen,
    tabCount: workspace.snapshot.tabs.length,
    shortcuts: terminalSettings.shortcuts,
    terminalPriorityShortcuts: terminalSettings.terminalPriorityShortcuts,
    onOpenCommandPalette: () => { setChromeDrawerOpen(false); setCommandPaletteOpen((openState) => !openState) },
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
    onToggleSftp: () => setSftpToggleSignal((value) => value + 1),
    onToggleOperations: () => setOperationsOpen((value) => !value),
    onToggleZoomPane: () => setZoomToggleSignal((value) => value + 1),
    onToggleFullscreen: handleToggleFullscreen,
  })

  const activeWorkspaceSessionId = workspace.activeTab ? workspace.runtime.sessionsByPane[workspace.activeTab.activePaneId] : undefined
  const activeWorkspaceSession = sessions.find((candidate) => candidate.id === activeWorkspaceSessionId)
  const connectedSessionCount = useMemo(
    () => sessions.filter((candidate) => candidate.status === 'connected').length,
    [sessions],
  )

  const paletteItems = useMemo<PaletteItem[]>(() => {
    const items: PaletteItem[] = []
    for (const tab of workspace.snapshot.tabs) {
      items.push({
        id: `tab:${tab.id}`,
        kind: 'tab',
        title: tab.title,
        subtitle: `${leafNodes(tab.root).length} 个窗格`,
        badge: tab.id === workspace.snapshot.activeTabId ? '当前' : undefined,
        keywords: 'tab workspace',
        run: () => {
          setView('connections')
          workspace.activateTab(tab.id)
        },
      })
    }
    const defaultLocal = resolveDefaultLocalTarget(detectedLocalShells, localProfiles)
    items.push({
      id: 'local:default',
      kind: 'local',
      title: '打开默认本地终端',
      subtitle: defaultLocal ? `${defaultLocal.name} (${formatShellKindBadge(defaultLocal.shellKind)})` : '自动选择本机 Shell',
      keywords: 'local terminal shell conpty powershell cmd bash wsl',
      run: () => { void openLocalSession() },
    })
    for (const shell of detectedLocalShells) {
      items.push({
        id: `local:detected:${shell.id}`,
        kind: 'local',
        title: `本地 · ${shell.name}`,
        subtitle: shell.executable,
        badge: formatShellKindBadge(shell.shellKind),
        keywords: `local pty ${shell.shellKind} ${shell.name}`,
        run: () => { void openLocalSession(shell.id, shell.name) },
      })
    }
    for (const profile of localProfiles.profiles) {
      items.push({
        id: `local:profile:${profile.id}`,
        kind: 'local',
        title: `本地配置 · ${profile.name}`,
        subtitle: profile.workingDirectory ? `${profile.executable} · ${profile.workingDirectory}` : profile.executable,
        badge: formatShellKindBadge(profile.shellKind),
        keywords: `local profile ${profile.shellKind} ${profile.name}`,
        run: () => { void openLocalSession(profile.id, profile.name) },
      })
    }
    for (const profile of assets?.connections ?? []) {
      items.push({
        id: `conn:${profile.id}`,
        kind: 'connection',
        title: profile.name,
        subtitle: `${profile.username}@${profile.host}:${profile.port}`,
        environmentTag: profile.environmentTag,
        keywords: `${profile.note ?? ''} ${profile.host} ${profile.username} ${(profile.tags ?? []).join(' ')}`,
        run: () => {
          setView('connections')
          setQuickSource(undefined)
          setDialogDraft(draftFromProfile(profile))
          setAutoConnectSaved(true)
          setConnectionDialogOpen(true)
        },
      })
    }
    for (const command of quickCommands.commands) {
      const canPasteDirectly = command.parameters.length === 0 && activeWorkspaceSession?.status === 'connected'
      items.push({
        id: `cmd:${command.id}`,
        kind: 'command',
        title: command.name,
        subtitle: command.command,
        badge: canPasteDirectly ? '粘贴到终端' : '在运维面板打开',
        keywords: command.description ?? '',
        run: () => {
          setView('connections')
          if (canPasteDirectly && activeWorkspaceSession) {
            try {
              const rendered = renderQuickCommand(command, {}).text
              void writeSession(activeWorkspaceSession.id, rendered)
              return
            } catch {
              // Fall back to opening the operations panel when parameters are required.
            }
          }
          setOperationsOpen(true)
        },
      })
    }
    items.push(
      {
        id: 'action:new-connection',
        kind: 'action',
        title: '新建 SSH 连接',
        subtitle: '打开连接配置对话框',
        keywords: 'new connection ssh',
        run: () => {
          setView('connections')
          setQuickSource(undefined)
          setDialogDraft({ ...initialConnectionDraft, timeoutSeconds: terminalSettings.connectionTimeoutSeconds })
          setConnectionDialogOpen(true)
        },
      },
      {
        id: 'action:open-identities',
        kind: 'action',
        title: '管理共享凭据与身份模板',
        subtitle: '集中管理多主机复用的用户名与安全凭据',
        keywords: 'identity credential template shared vault',
        run: () => { setChromeDrawerOpen(false); setIdentityModalOpen(true) },
      },
      {
        id: 'action:open-ssh-keys',
        kind: 'action',
        title: 'SSH 密钥生成与公钥部署',
        subtitle: '生成 Ed25519/RSA 密钥或部署到已连接服务器',
        keywords: 'ssh keygen keypair authorized_keys deploy',
        run: () => { setChromeDrawerOpen(false); setSshKeyModalOpen(true) },
      },
      {
        id: 'action:import-ssh-config',
        kind: 'action',
        title: '导入 ~/.ssh/config',
        subtitle: '解析 OpenSSH 配置文件并预览导入主机与隧道',
        keywords: 'ssh config import proxyjump',
        run: () => { setChromeDrawerOpen(false); setSshConfigImportOpen(true) },
      },
      {
        id: 'action:split-h',
        kind: 'action',
        title: '向右拆分窗格',
        shortcut: terminalSettings.shortcuts.splitHorizontal,
        keywords: 'split horizontal',
        run: () => { setView('connections'); splitWorkspace('horizontal') },
      },
      {
        id: 'action:split-v',
        kind: 'action',
        title: '向下拆分窗格',
        shortcut: terminalSettings.shortcuts.splitVertical,
        keywords: 'split vertical',
        run: () => { setView('connections'); splitWorkspace('vertical') },
      },
      {
        id: 'action:toggle-sftp',
        kind: 'action',
        title: '切换 SFTP 文件面板',
        shortcut: terminalSettings.shortcuts.toggleSftp,
        keywords: 'sftp files',
        run: () => { setView('connections'); setSftpToggleSignal((value) => value + 1) },
      },
      {
        id: 'action:toggle-ops',
        kind: 'action',
        title: tr('operationsPanel'),
        shortcut: terminalSettings.shortcuts.toggleOperations,
        keywords: 'operations quick commands monitor batch exec',
        run: () => { setView('connections'); setOperationsOpen((value) => !value) },
      },
      {
        id: 'action:toggle-zoom-pane',
        kind: 'action',
        title: tr('zoomPane'),
        shortcut: terminalSettings.shortcuts.toggleZoomPane,
        keywords: 'zoom pane maximize restore focus',
        run: () => { setView('connections'); setZoomToggleSignal((value) => value + 1) },
      },
      {
        id: 'action:toggle-fullscreen',
        kind: 'action',
        title: fullscreen ? tr('exitFullscreenMode') : tr('fullscreenMode'),
        shortcut: terminalSettings.shortcuts.toggleFullscreen,
        keywords: 'fullscreen focus mode f11',
        run: () => { handleToggleFullscreen() },
      },
      {
        id: 'action:open-serial',
        kind: 'action',
        title: tr('openSerialConsole'),
        subtitle: 'COM / Serial / Baud Rate',
        keywords: 'serial com uart baud rate console',
        run: () => { setChromeDrawerOpen(false); setSerialModalOpen(true) },
      },
      {
        id: 'action:open-container',
        kind: 'action',
        title: tr('openContainerShell'),
        subtitle: 'Docker / Kubernetes Pod Exec',
        keywords: 'docker kubernetes k8s pod container exec shell',
        run: () => { setChromeDrawerOpen(false); setContainerModalOpen(true) },
      },
      ...(!isDetachedWindow && workspace.activeTab ? [{
        id: 'action:detach-tab',
        kind: 'action' as const,
        title: tr('detachTab'),
        subtitle: workspace.activeTab.title,
        keywords: 'detach window multi-window popout',
        run: () => { if (workspace.activeTab) void handleDetachTab(workspace.activeTab.id) },
      }] : []),
      {
        id: 'action:switch-language',
        kind: 'action',
        title: locale === 'zh-CN' ? 'Switch UI Language to English' : '切换界面语言为简体中文',
        subtitle: locale === 'zh-CN' ? 'en-US' : 'zh-CN',
        keywords: 'language i18n english chinese locale',
        run: () => {
          const nextLocale: AppLocale = locale === 'zh-CN' ? 'en-US' : 'zh-CN'
          void updateSettings(normalizeTerminalSettings({ ...terminalSettings, language: nextLocale }))
        },
      },
      {
        id: 'action:open-cast-player',
        kind: 'action',
        title: '回放 .cast 会话录制',
        subtitle: '打开 asciinema v2 (.cast) 本地回放播放器',
        keywords: 'cast asciinema replay recording player',
        run: () => { setChromeDrawerOpen(false); setCastPlayerState({ open: true }) },
      },
      {
        id: 'action:nav-tunnels',
        kind: 'action',
        title: '打开 SSH 隧道管理',
        keywords: 'tunnel port forward socks5',
        run: () => { setChromeDrawerOpen(false); setView('tunnels') },
      },
      {
        id: 'action:nav-shortcuts',
        kind: 'action',
        title: '打开快捷键设置',
        keywords: 'settings shortcuts keybindings',
        run: () => { setChromeDrawerOpen(false); setSettingsSectionRequest('shortcuts'); setView('settings') },
      },
      {
        id: 'action:nav-local',
        kind: 'action',
        title: '打开本地终端与 Shell 配置',
        keywords: 'local pty shell powershell cmd wsl profiles',
        run: () => { setChromeDrawerOpen(false); setSettingsSectionRequest('local'); setView('settings') },
      },
      {
        id: 'action:nav-settings',
        kind: 'action',
        title: '打开终端与偏好设置',
        keywords: 'settings theme font',
        run: () => { setChromeDrawerOpen(false); setSettingsSectionRequest('terminal'); setView('settings') },
      },
    )
    return items
  }, [activeWorkspaceSession, assets?.connections, detectedLocalShells, fullscreen, handleDetachTab, handleToggleFullscreen, isDetachedWindow, localProfiles, locale, openLocalSession, quickCommands.commands, splitWorkspace, terminalSettings, tr, updateSettings, workspace])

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
    if (session.reconnectSource.kind === 'local') {
      void restartLocalSession(sessionId, session.reconnectSource.request).catch((cause) => {
        const cmdErr = normalizeCommandError(cause)
        void dialog.alert({ title: t('cannotRestartLocalTerminal'), message: `${cmdErr.message} (${cmdErr.code})` })
      })
      return
    }
    if (session.reconnectSource.kind === 'serial') {
      void openSerialSession(session.reconnectSource.request).catch((cause) => {
        const cmdErr = normalizeCommandError(cause)
        void dialog.alert({ title: t('serialConsole'), message: `${cmdErr.message} (${cmdErr.code})` })
      })
      return
    }
    cancelAutoReconnect(sessionId)
    setQuickSource(undefined)
    setReconnectSessionId(sessionId)
    setDialogDraft(session.reconnectSource.draft)
    setConnectionDialogOpen(true)
  }

  const batchConnect = async (profiles: ConnectionProfile[]) => {
    const keepalive = {
      enabled: terminalSettings.keepaliveEnabled,
      seconds: terminalSettings.keepaliveSeconds,
    }
    const failures: string[] = []
    let promptProfile: ConnectionProfile | undefined
    for (const profile of profiles) {
      if (profile.authType === 'keyboardInteractive') {
        if (!promptProfile) promptProfile = profile
        else failures.push(`${profile.name}: 需要交互认证确认`)
        continue
      }
      try {
        const hostKey = await inspectSavedSshHostKey(crypto.randomUUID(), profile.id, undefined, keepalive)
        if (hostKey.status !== 'trusted') {
          if (!promptProfile) promptProfile = profile
          else failures.push(`${profile.name}: 主机密钥指纹需确认`)
          continue
        }
        const approval: HostKeyApproval = {
          fingerprintSha256: hostKey.fingerprintSha256,
          action: 'useTrusted',
        }
        const session = await startSavedSession(
          crypto.randomUUID(),
          profile.id,
          undefined,
          approval,
          toReconnectDraft(draftFromProfile(profile)),
          keepalive,
        )
        const reference: RestorableSessionRef = {
          connectionId: profile.id,
          title: profile.name,
          reconnect: {
            enabled: terminalSettings.autoReconnectEnabled,
            maxAttempts: terminalSettings.autoReconnectMaxAttempts,
            baseDelaySeconds: terminalSettings.autoReconnectBaseDelaySeconds,
          },
        }
        setView('connections')
        workspaceRef.current.attachSession(session, reference)
        await new Promise((resolve) => window.setTimeout(resolve, 0))
      } catch (cause) {
        failures.push(`${profile.name}: ${normalizeCommandError(cause).message}`)
      }
    }
    await refreshAssets()
    if (promptProfile) {
      setQuickSource(undefined)
      setDialogDraft(draftFromProfile(promptProfile))
      setAutoConnectSaved(true)
      setConnectionDialogOpen(true)
    }
    if (failures.length > 0) {
      void dialog.alert({
        title: '批量连接未全部完成',
        message: failures.join('\n'),
      })
    }
  }

  if (isDetachedWindow) {
    return (
      <main className={`app-shell detached-shell${fullscreen ? ' fullscreen-focus' : ''}`}>
        <section className="application-area detached-area">
          <WorkspaceView
            tabs={workspace.snapshot.tabs}
            activeTabId={workspace.snapshot.activeTabId}
            sessionsByPane={workspace.runtime.sessionsByPane}
            sessions={sessions}
            assets={assets}
            detectedLocalShells={detectedLocalShells}
            localProfiles={localProfiles}
            recentlyClosedCount={0}
            settings={terminalSettings}
            error={error ?? workspace.error}
            warning={workspace.warning}
            operationsOpen={operationsOpen}
            sftpToggleSignal={sftpToggleSignal}
            zoomToggleSignal={zoomToggleSignal}
            fullscreen={fullscreen}
            onToggleFullscreen={handleToggleFullscreen}
            isDetachedWindow
            onMergeToMain={() => { void handleMergeToMain() }}
            onToggleOperations={() => setOperationsOpen((value) => !value)}
            onCloseOperations={() => setOperationsOpen(false)}
            onOpenCastPlayer={(path) => setCastPlayerState({ open: true, path })}
            onOpenCommandPalette={() => setCommandPaletteOpen(true)}
            onQuickCommandsChanged={setQuickCommands}
            onNewConnection={() => { setQuickSource(undefined); setDialogDraft({ ...initialConnectionDraft, timeoutSeconds: terminalSettings.connectionTimeoutSeconds }); setConnectionDialogOpen(true) }}
            onStartLocalSession={(profileId, title) => { void openLocalSession(profileId, title) }}
            onActivateTab={workspace.activateTab}
            onActivatePane={workspace.activatePane}
            onSplit={splitWorkspace}
            onClosePane={(tabId, paneId) => { void requestClosePane(tabId, paneId) }}
            onCloseTab={(tabId) => { void requestCloseTab(tabId) }}
            onResizeSplit={workspace.resizeSplit}
            onSwapPanes={workspace.swapPanes}
            onReorderTab={workspace.reorderTab}
            onRestorePane={() => undefined}
            onDuplicateConnection={() => undefined}
            onRestoreRecentlyClosed={() => undefined}
            onApplyTemplate={workspace.applyPaneTemplate}
            onReconnectSession={openReconnect}
            onCancelAutoReconnect={cancelAutoReconnect}
            onOpenNavigation={() => undefined}
          />
        </section>
        <CommandPalette
          open={commandPaletteOpen}
          items={paletteItems}
          shortcutHint={terminalSettings.shortcuts.commandPalette}
          onClose={() => setCommandPaletteOpen(false)}
        />
        <CastPlayerModal
          open={castPlayerState.open}
          initialPath={castPlayerState.path}
          settings={terminalSettings}
          onClose={() => setCastPlayerState({ open: false })}
        />
      </main>
    )
  }

  return (
    <main className={`app-shell${immersiveWorkspace ? ' immersive-workspace' : ''}${chromeDrawerOpen ? ' chrome-drawer-open' : ''}${fullscreen ? ' fullscreen-focus' : ''}`}>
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
            <Icon name="terminal" />
            <span className="nav-label">{tr('workspaceNav')}</span>
            {connectedSessionCount > 0 && (
              <span
                className="nav-badge"
                aria-label={`${connectedSessionCount} ${tr('activeSessionsCount')}`}
              >
                {connectedSessionCount}
              </span>
            )}
          </button>
          <button
            className={view === 'tunnels' ? 'nav-item active' : 'nav-item'}
            type="button"
            onClick={() => { setChromeDrawerOpen(false); setView('tunnels') }}
            aria-current={view === 'tunnels' ? 'page' : undefined}
          >
            <Icon name="tunnel" />
            <span className="nav-label">{tr('tunnels')}</span>
          </button>
          <button
            className={view === 'settings' ? 'nav-item active' : 'nav-item'}
            type="button"
            onClick={() => { setChromeDrawerOpen(false); setView('settings') }}
            aria-current={view === 'settings' ? 'page' : undefined}
          >
            <Icon name="settings" />
            <span className="nav-label">{t('settings')}</span>
          </button>
        </div>

        <button
          className="nav-palette-trigger"
          type="button"
          onClick={() => { setChromeDrawerOpen(false); setCommandPaletteOpen(true) }}
          title={`${tr('commandPaletteShort')} (${terminalSettings.shortcuts.commandPalette})`}
          aria-label={tr('commandPaletteLabel')}
        >
          <Icon name="command" />
          <span className="nav-palette-label">{tr('commandPaletteShort')}</span>
          <kbd>{terminalSettings.shortcuts.commandPalette}</kbd>
        </button>

        <div className="nav-footer">
          <div className="nav-version-row">
            <span className="phase-chip">
              {health?.appVersion && health.appVersion !== 'browser-preview'
                ? `v${health.appVersion}`
                : t('healthUnavailable')}
            </span>
          </div>
          <div className="health-row">
            <span className={`health-dot ${healthError ? 'error' : health ? 'ready' : ''}`} />
            <span>{healthError ?? (health ? t('healthReady') : t('healthChecking'))}</span>
          </div>
        </div>
      </nav>

      <section className="application-area">
        {view === 'connections' ? (
          <>
            <ConnectionsPanel
              assets={assets}
              detectedLocalShells={detectedLocalShells}
              localProfiles={localProfiles}
              activeSessionTitles={new Set(sessions.map((session) => session.title))}
              commandPaletteShortcut={terminalSettings.shortcuts.commandPalette}
              error={assetError}
              onOpenCommandPalette={() => setCommandPaletteOpen(true)}
              onOpenLocalSession={(profileId, title) => { void openLocalSession(profileId, title) }}
              onManageLocalProfiles={() => { setChromeDrawerOpen(false); setSettingsSectionRequest('local'); setView('settings') }}
              onNewConnection={() => { setQuickSource(undefined); setDialogDraft({ ...initialConnectionDraft, timeoutSeconds: terminalSettings.connectionTimeoutSeconds }); setConnectionDialogOpen(true) }}
              onOpenConnection={(profile) => { setQuickSource(undefined); setDialogDraft(draftFromProfile(profile)); setConnectionDialogOpen(true) }}
              onConnectConnection={(profile) => { setQuickSource(undefined); setDialogDraft(draftFromProfile(profile)); setAutoConnectSaved(true); setConnectionDialogOpen(true) }}
              onQuickConnection={(draft, source) => { setQuickSource(source); setDialogDraft({ ...draft, timeoutSeconds: terminalSettings.connectionTimeoutSeconds }); setConnectionDialogOpen(true) }}
              onCopy={(id) => runAssetAction(() => copyConnectionProfile(id))}
              onDelete={async (profile) => {
                if (await dialog.confirm({ title: `删除连接“${profile.name}”`, message: '已建立的会话不会关闭，本地私钥文件不会被删除。', confirmLabel: '确认删除', danger: true })) {
                  await runAssetAction(() => deleteConnectionProfile(profile.id))
                }
              }}
              onCreateGroup={(name, parentGroupId) => runAssetAction(() => saveConnectionGroup(name, undefined, parentGroupId))}
              onRenameGroup={(id, name, parentGroupId) => runAssetAction(() => saveConnectionGroup(name, id, parentGroupId))}
              onDeleteGroup={async (id, name) => {
                if (await dialog.confirm({ title: `删除分组“${name}”`, message: '子分组将自动提升到上一级，组内连接将移入默认分组。', confirmLabel: '确认删除', danger: true })) {
                  await runAssetAction(() => deleteConnectionGroup(id))
                }
              }}
              onToggleFavorite={(id, favorite) => runAssetAction(() => toggleConnectionFavorite(id, favorite))}
              onMoveConnections={(connectionIds, targetGroupId) => runAssetAction(() => moveConnectionsToGroup(connectionIds, targetGroupId))}
              onBatchDelete={(connectionIds) => runAssetAction(() => deleteConnectionsBatch(connectionIds))}
              onBatchConnect={(profiles) => { void batchConnect(profiles) }}
              onOpenIdentities={() => setIdentityModalOpen(true)}
              onOpenSshKeys={() => setSshKeyModalOpen(true)}
              onOpenSshConfigImport={() => setSshConfigImportOpen(true)}
              onOpenSerialModal={() => setSerialModalOpen(true)}
              onOpenContainerModal={() => setContainerModalOpen(true)}
              onOpenCastPlayer={() => setCastPlayerState({ open: true })}
            />
            <WorkspaceView
              tabs={workspace.snapshot.tabs}
              activeTabId={workspace.snapshot.activeTabId}
              sessionsByPane={workspace.runtime.sessionsByPane}
              sessions={sessions}
              assets={assets}
              detectedLocalShells={detectedLocalShells}
              localProfiles={localProfiles}
              recentlyClosedCount={workspace.snapshot.recentlyClosed.length}
              settings={terminalSettings}
              error={error ?? workspace.error}
              warning={workspace.warning}
              operationsOpen={operationsOpen}
              sftpToggleSignal={sftpToggleSignal}
              zoomToggleSignal={zoomToggleSignal}
              fullscreen={fullscreen}
              onToggleFullscreen={handleToggleFullscreen}
              onDetachTab={(tabId) => { void handleDetachTab(tabId) }}
              onOpenSerialModal={() => setSerialModalOpen(true)}
              onOpenContainerModal={() => setContainerModalOpen(true)}
              onOpenCommandPalette={() => setCommandPaletteOpen(true)}
              onOpenSshConfigImport={() => setSshConfigImportOpen(true)}
              onToggleOperations={() => setOperationsOpen((value) => !value)}
              onCloseOperations={() => setOperationsOpen(false)}
              onOpenCastPlayer={(path) => setCastPlayerState({ open: true, path })}
              onQuickCommandsChanged={setQuickCommands}
              onNewConnection={() => { setQuickSource(undefined); setDialogDraft({ ...initialConnectionDraft, timeoutSeconds: terminalSettings.connectionTimeoutSeconds }); setConnectionDialogOpen(true) }}
              onStartLocalSession={(profileId, title) => { void openLocalSession(profileId, title) }}
              onActivateTab={workspace.activateTab}
              onActivatePane={workspace.activatePane}
              onSplit={splitWorkspace}
              onClosePane={(tabId, paneId) => { void requestClosePane(tabId, paneId) }}
              onCloseTab={(tabId) => { void requestCloseTab(tabId) }}
              onResizeSplit={workspace.resizeSplit}
              onSwapPanes={workspace.swapPanes}
              onReorderTab={workspace.reorderTab}
              onRestorePane={(tabId, paneId, reference) => {
                workspace.activatePane(tabId, paneId)
                if (reference.backendType === 'localPty') {
                  void openLocalSession(reference.localProfileId, reference.title)
                  return
                }
                if (reference.backendType === 'serial') {
                  setSerialModalOpen(true)
                  return
                }
                const profile = assets?.connections.find((candidate) => candidate.id === reference.connectionId)
                if (!profile) return
                setQuickSource(undefined); setDialogDraft(draftFromProfile(profile)); setConnectionDialogOpen(true)
              }}
              onDuplicateConnection={(reference) => {
                if (reference.backendType === 'localPty') {
                  workspace.createTab(reference.title ?? t('localTerminal'), reference)
                  void openLocalSession(reference.localProfileId, reference.title)
                  return
                }
                if (reference.backendType === 'serial') {
                  setSerialModalOpen(true)
                  return
                }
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
          <SettingsView
            currentVersion={health?.appVersion ?? '—'}
            settings={terminalSettings}
            assets={assets}
            detectedLocalShells={detectedLocalShells}
            localProfiles={localProfiles}
            error={settingsError}
            requestedSection={settingsSectionRequest}
            onSectionHandled={() => setSettingsSectionRequest(undefined)}
            onAssetsChanged={refreshAssets}
            onRefreshLocalShells={refreshDetectedShells}
            onLocalProfilesChanged={setLocalProfiles}
            onOpenLocalSession={(profileId, title) => { void openLocalSession(profileId, title) }}
            onOpenIdentities={() => setIdentityModalOpen(true)}
            onOpenSshKeys={() => setSshKeyModalOpen(true)}
            onOpenSshConfigImport={() => setSshConfigImportOpen(true)}
            onChange={(value) => void updateSettings(value)}
          />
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
        identities={assets?.identities}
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
      <CommandPalette
        open={commandPaletteOpen}
        items={paletteItems}
        shortcutHint={terminalSettings.shortcuts.commandPalette}
        onClose={() => setCommandPaletteOpen(false)}
      />
      <IdentityManagerModal
        open={identityModalOpen}
        identities={assets?.identities ?? []}
        onClose={() => setIdentityModalOpen(false)}
        onChanged={refreshAssets}
      />
      <SshKeyManagerModal
        open={sshKeyModalOpen}
        sessions={sessions}
        onClose={() => setSshKeyModalOpen(false)}
      />
      <SshConfigImportModal
        open={sshConfigImportOpen}
        groups={assets?.groups ?? []}
        defaultGroupId={assets?.defaultGroupId ?? 'default'}
        onClose={() => setSshConfigImportOpen(false)}
        onImported={refreshAssets}
      />
      <CastPlayerModal
        open={castPlayerState.open}
        initialPath={castPlayerState.path}
        settings={terminalSettings}
        onClose={() => setCastPlayerState({ open: false })}
      />
      <SerialConnectModal
        open={serialModalOpen}
        onClose={() => setSerialModalOpen(false)}
        onConnect={openSerialSession}
      />
      <ContainerQuickModal
        open={containerModalOpen}
        onClose={() => setContainerModalOpen(false)}
        onConnect={openContainerSession}
      />
    </main>
  )
}

interface ConnectionsPanelProps {
  assets?: ConnectionAssetSnapshot
  detectedLocalShells: DetectedLocalShell[]
  localProfiles: LocalProfileSnapshot
  activeSessionTitles: Set<string>
  commandPaletteShortcut: string
  error?: string
  onOpenCommandPalette: () => void
  onOpenLocalSession: (profileId?: string, title?: string) => void
  onManageLocalProfiles: () => void
  onNewConnection: () => void
  onOpenConnection: (profile: ConnectionProfile) => void
  onConnectConnection: (profile: ConnectionProfile) => void
  onQuickConnection: (draft: ConnectionDraft, source: string) => void
  onCopy: (id: string) => Promise<void>
  onDelete: (profile: ConnectionProfile) => Promise<void>
  onCreateGroup: (name: string, parentGroupId?: string) => Promise<void>
  onRenameGroup: (id: string, name: string, parentGroupId?: string) => Promise<void>
  onDeleteGroup: (id: string, name: string) => Promise<void>
  onToggleFavorite: (id: string, favorite: boolean) => Promise<void>
  onMoveConnections: (connectionIds: string[], targetGroupId: string) => Promise<void>
  onBatchDelete: (connectionIds: string[]) => Promise<void>
  onBatchConnect: (profiles: ConnectionProfile[]) => void
  onOpenIdentities: () => void
  onOpenSshKeys: () => void
  onOpenSshConfigImport: () => void
  onOpenSerialModal: () => void
  onOpenContainerModal: () => void
  onOpenCastPlayer: () => void
}

function ConnectionsPanel({
  assets,
  detectedLocalShells,
  localProfiles,
  activeSessionTitles,
  commandPaletteShortcut,
  error,
  onOpenCommandPalette,
  onOpenLocalSession,
  onManageLocalProfiles,
  onNewConnection,
  onOpenConnection,
  onConnectConnection,
  onQuickConnection,
  onCopy,
  onDelete,
  onCreateGroup,
  onRenameGroup,
  onDeleteGroup,
  onToggleFavorite,
  onMoveConnections,
  onBatchDelete,
  onBatchConnect,
  onOpenIdentities,
  onOpenSshKeys,
  onOpenSshConfigImport,
  onOpenSerialModal,
  onOpenContainerModal,
  onOpenCastPlayer,
}: ConnectionsPanelProps) {
  const { locale, t: tr } = useI18n()
  const dialog = useDialog()
  const [sidebarTab, setSidebarTab] = useState<'hosts' | 'local'>('hosts')
  const [query, setQuery] = useState('')
  const [quickTarget, setQuickTarget] = useState('')
  const [quickError, setQuickError] = useState<string>()
  const [selectedId, setSelectedId] = useState<string>()
  const [collapsedGroups, setCollapsedGroups] = useState<Set<string>>(() => new Set())
  const [draggedConnectionId, setDraggedConnectionId] = useState<string>()
  const [dragOverGroupId, setDragOverGroupId] = useState<string>()
  const [batchMode, setBatchMode] = useState(false)
  const [selectedBatchIds, setSelectedBatchIds] = useState<Set<string>>(() => new Set())
  const [batchTargetGroupId, setBatchTargetGroupId] = useState(assets?.defaultGroupId ?? 'default')

  useEffect(() => {
    if (!assets) return
    if (!assets.groups.some((group) => group.id === batchTargetGroupId)) {
      setBatchTargetGroupId(assets.defaultGroupId)
    }
    setSelectedBatchIds((current) => {
      const valid = new Set(assets.connections.map((item) => item.id))
      const next = new Set([...current].filter((id) => valid.has(id)))
      return next.size === current.size ? current : next
    })
  }, [assets, batchTargetGroupId])

  const filteredConnections = useMemo(
    () => filterConnections(assets?.connections ?? [], query),
    [assets?.connections, query],
  )
  const filteredIds = useMemo(
    () => new Set(filteredConnections.map((profile) => profile.id)),
    [filteredConnections],
  )
  const groupTree = useMemo(() => buildGroupTree(assets?.groups ?? []), [assets?.groups])
  const groupOptions = useMemo(() => flattenGroupOptions(assets?.groups ?? []), [assets?.groups])
  const identityNames = useMemo(
    () => new Map((assets?.identities ?? []).map((identity) => [identity.id, identity.name])),
    [assets?.identities],
  )
  const connectionsByGroup = useMemo(() => {
    const map = new Map<string, ConnectionProfile[]>()
    for (const profile of assets?.connections ?? []) {
      if (!filteredIds.has(profile.id)) continue
      const bucket = map.get(profile.groupId) ?? []
      bucket.push(profile)
      map.set(profile.groupId, bucket)
    }
    for (const bucket of map.values()) {
      bucket.sort((a, b) => Number(Boolean(b.favorite)) - Number(Boolean(a.favorite)) || a.name.localeCompare(b.name, 'zh-CN'))
    }
    return map
  }, [assets?.connections, filteredIds])

  const hasSubtreeMatches = useCallback((node: GroupTreeNode): boolean => {
    if ((connectionsByGroup.get(node.group.id)?.length ?? 0) > 0) return true
    return node.children.some((child) => hasSubtreeMatches(child))
  }, [connectionsByGroup])

  const openQuick = () => {
    try {
      const parsed = parseQuickTarget(quickTarget)
      setQuickError(undefined)
      onQuickConnection({ ...initialConnectionDraft, ...parsed, name: parsed.host }, quickTarget)
    } catch (cause) {
      setQuickError(cause instanceof Error ? cause.message : String(cause))
    }
  }

  const toggleGroupCollapsed = (groupId: string) => {
    setCollapsedGroups((current) => {
      const next = new Set(current)
      if (next.has(groupId)) next.delete(groupId)
      else next.add(groupId)
      return next
    })
  }

  const toggleBatchItem = (id: string) => {
    setSelectedBatchIds((current) => {
      const next = new Set(current)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  const renderGroupNode = (node: GroupTreeNode): ReactNode => {
    const { group } = node
    if (query.trim() && !hasSubtreeMatches(node)) return null
    const profiles = connectionsByGroup.get(group.id) ?? []
    const isCollapsed = collapsedGroups.has(group.id) && !query.trim()
    const isDropTarget = dragOverGroupId === group.id
    return (
      <section className="connection-group" key={group.id}>
        <div
          className={`group-heading${isDropTarget ? ' group-drop-target' : ''}`}
          style={{ paddingLeft: `${node.depth * 14}px` }}
          onDragOver={(event) => {
            if (batchMode) return
            event.preventDefault()
            setDragOverGroupId(group.id)
          }}
          onDragLeave={() => {
            if (dragOverGroupId === group.id) setDragOverGroupId(undefined)
          }}
          onDrop={(event) => {
            if (batchMode) return
            event.preventDefault()
            const droppedId = event.dataTransfer.getData('text/plain') || draggedConnectionId
            setDragOverGroupId(undefined)
            setDraggedConnectionId(undefined)
            if (droppedId) void onMoveConnections([droppedId], group.id)
          }}
        >
          <button
            type="button"
            className="group-collapse-toggle"
            aria-label={`${isCollapsed ? '展开' : '折叠'}${group.name}`}
            onClick={() => toggleGroupCollapsed(group.id)}
          >
            <Icon name="chevron" />
            <span>{group.name}</span>
          </button>
          <span className="group-tools">
            <span className="count-badge">{profiles.length}</span>
            <button
              type="button"
              aria-label={`在${group.name}下新建子分组`}
              title="新建子分组"
              onClick={() => {
                void dialog.prompt({
                  title: `在“${group.name}”下新建子分组`,
                  placeholder: '输入子分组名称',
                  maxLength: 64,
                }).then((name) => {
                  if (name) void onCreateGroup(name, group.id)
                })
              }}
            >+</button>
            {assets && group.id !== assets.defaultGroupId && (
              <>
                <button
                  type="button"
                  aria-label={`重命名${group.name}`}
                  onClick={() => {
                    void dialog.prompt({
                      title: '重命名分组',
                      initialValue: group.name,
                      placeholder: '输入新的分组名称',
                      maxLength: 64,
                    }).then((name) => {
                      if (name) void onRenameGroup(group.id, name, group.parentGroupId)
                    })
                  }}
                >✎</button>
                <button type="button" aria-label={`删除${group.name}`} onClick={() => void onDeleteGroup(group.id, group.name)}>×</button>
              </>
            )}
          </span>
        </div>
        {!isCollapsed && (
          <>
            {profiles.map((profile) => {
              const env = profile.environmentTag ? ENVIRONMENT_TAG_META[profile.environmentTag] : undefined
              const identityName = profile.identityId ? identityNames.get(profile.identityId) : undefined
              const tags = (profile.tags ?? []).slice(0, 3)
              const checked = selectedBatchIds.has(profile.id)
              return (
                <article
                  className={`${selectedId === profile.id ? 'connection-list-item selected' : 'connection-list-item'}${profile.environmentTag ? ` env-border-${profile.environmentTag}` : ''}${draggedConnectionId === profile.id ? ' dragging' : ''}`}
                  style={{ marginLeft: `${Math.min(node.depth, 4) * 10}px` }}
                  key={profile.id}
                  draggable={!batchMode}
                  onDragStart={(event) => {
                    if (batchMode) return
                    event.dataTransfer.effectAllowed = 'move'
                    event.dataTransfer.setData('text/plain', profile.id)
                    setDraggedConnectionId(profile.id)
                  }}
                  onDragEnd={() => {
                    setDraggedConnectionId(undefined)
                    setDragOverGroupId(undefined)
                  }}
                  onDoubleClick={() => {
                    if (!batchMode) onConnectConnection(profile)
                  }}
                >
                  {batchMode ? (
                    <input
                      className="batch-checkbox"
                      type="checkbox"
                      checked={checked}
                      onChange={() => toggleBatchItem(profile.id)}
                      aria-label={`选择${profile.name}`}
                    />
                  ) : (
                    <span className="connection-list-icon"><Icon name="server" /></span>
                  )}
                  <button
                    className="connection-main"
                    type="button"
                    onClick={() => {
                      if (batchMode) toggleBatchItem(profile.id)
                      else setSelectedId(profile.id)
                    }}
                  >
                    <strong>
                      <span className={`status-dot ${activeSessionTitles.has(profile.name) ? 'online' : ''}`} />
                      {profile.name}
                      {env && <span className={`env-badge env-${profile.environmentTag}`}><i aria-hidden="true" />{env.shortLabel}</span>}
                      {identityName && <span className="identity-pill" title={`复用凭据模板: ${identityName}`}>{identityName}</span>}
                    </strong>
                    <span>{profile.username}@{profile.host}:{profile.port}</span>
                    {tags.length > 0 && (
                      <span className="conn-tags">
                        {tags.map((tag) => <span className="conn-tag" key={tag}>#{tag}</span>)}
                      </span>
                    )}
                  </button>
                  <div className="connection-actions" onDoubleClick={(event) => event.stopPropagation()}>
                    <button
                      type="button"
                      className={profile.favorite ? 'favorite-btn active' : 'favorite-btn'}
                      onClick={() => void onToggleFavorite(profile.id, !profile.favorite)}
                      aria-label={profile.favorite ? `取消收藏${profile.name}` : `收藏${profile.name}`}
                      title={profile.favorite ? '取消收藏' : '设为常用收藏'}
                    >{profile.favorite ? '★' : '☆'}</button>
                    <button type="button" onClick={() => onOpenConnection(profile)} aria-label={`编辑${profile.name}`}>✎</button>
                    <button type="button" onClick={() => void onCopy(profile.id)} aria-label={`复制${profile.name}`}>⧉</button>
                    <button type="button" onClick={() => void onDelete(profile)} aria-label={`删除${profile.name}`}>×</button>
                  </div>
                </article>
              )
            })}
            {node.children.length > 0 && (
              <div className="group-tree-children">
                {node.children.map((child) => renderGroupNode(child))}
              </div>
            )}
          </>
        )}
      </section>
    )
  }

  const selectedBatchProfiles = (assets?.connections ?? []).filter((profile) => selectedBatchIds.has(profile.id))
  const normalizedQuery = query.trim().toLowerCase()
  const filteredLocalShells = useMemo(
    () => (normalizedQuery
      ? detectedLocalShells.filter((shell) => `${shell.name} ${shell.shellKind} ${shell.executable}`.toLowerCase().includes(normalizedQuery))
      : detectedLocalShells),
    [detectedLocalShells, normalizedQuery],
  )
  const filteredLocalProfiles = useMemo(
    () => (normalizedQuery
      ? localProfiles.profiles.filter((profile) => `${profile.name} ${profile.shellKind} ${profile.executable}`.toLowerCase().includes(normalizedQuery))
      : localProfiles.profiles),
    [localProfiles.profiles, normalizedQuery],
  )
  const defaultLocalTarget = resolveDefaultLocalTarget(detectedLocalShells, localProfiles)

  const promptNewRootGroup = () => {
    void dialog.prompt({
      title: tr('newGroup'),
      placeholder: locale === 'en-US' ? 'Enter group name' : '输入分组名称',
      maxLength: 64,
    }).then((name) => {
      if (name?.trim()) void onCreateGroup(name.trim())
    })
  }

  return (
    <aside className="connections-panel" aria-label={t('connectionCenter')}>
      <header className="panel-header">
        <div>
          <span className="eyebrow">{sidebarTab === 'hosts' ? 'SSH' : 'LOCAL'}</span>
          <h1>{t('connectionCenter')}</h1>
        </div>
        <div className="panel-header-actions">
          <DropdownMenu
            triggerIcon="plus"
            triggerClassName="icon-button"
            ariaLabel={tr('createMenu')}
            title={tr('createMenu')}
            align="right"
          >
            <MenuSection label={tr('groupSectionSessions')}>
              <MenuItem icon="connection" label={tr('newSshHost')} onClick={onNewConnection} />
              <MenuItem icon="terminal" label={tr('openLocalTerminal')} onClick={() => onOpenLocalSession()} />
              <MenuItem icon="plug" label={tr('openSerialConsole')} onClick={onOpenSerialModal} />
              <MenuItem icon="box" label={tr('openContainerShell')} onClick={onOpenContainerModal} />
            </MenuSection>
            <MenuDivider />
            <MenuSection label={tr('groupSectionAssets')}>
              <MenuItem icon="folder" label={tr('newGroup')} onClick={() => { setSidebarTab('hosts'); promptNewRootGroup() }} />
              <MenuItem icon="download" label={tr('importSshConfigFull')} onClick={onOpenSshConfigImport} />
            </MenuSection>
          </DropdownMenu>
          <DropdownMenu
            triggerIcon="more"
            triggerClassName="icon-button"
            ariaLabel={tr('manageMenu')}
            title={tr('manageMenu')}
            active={batchMode}
            align="right"
          >
            <MenuItem
              icon="sliders"
              label={batchMode ? tr('exitMultiSelect') : tr('multiSelect')}
              active={batchMode}
              onClick={() => {
                setSidebarTab('hosts')
                setBatchMode((current) => !current)
                setSelectedBatchIds(new Set())
              }}
            />
            <MenuDivider />
            <MenuSection label={tr('groupSectionVault')}>
              <MenuItem icon="shield" label={tr('credentialTemplates')} onClick={onOpenIdentities} />
              <MenuItem icon="key" label={tr('sshKeysManager')} onClick={onOpenSshKeys} />
            </MenuSection>
            <MenuDivider />
            <MenuSection label={tr('groupSectionTools')}>
              <MenuItem icon="terminal" label={tr('localSettings')} onClick={onManageLocalProfiles} />
              <MenuItem icon="log" label={tr('playbackCast')} onClick={onOpenCastPlayer} />
            </MenuSection>
          </DropdownMenu>
        </div>
      </header>

      <label className="search-field">
        <Icon name="search" />
        <input
          type="search"
          placeholder={sidebarTab === 'hosts' ? t('searchConnections') : tr('localDevicesTab')}
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          aria-label={t('searchConnections')}
        />
        <button className="search-shortcut-button" type="button" onClick={onOpenCommandPalette} title={`打开全局命令面板 (${commandPaletteShortcut})`}>
          <kbd>{commandPaletteShortcut}</kbd>
        </button>
      </label>

      <div className="sidebar-scope-tabs" role="tablist" aria-label={tr('connectionCenter')}>
        <button
          type="button"
          role="tab"
          aria-selected={sidebarTab === 'hosts'}
          className={sidebarTab === 'hosts' ? 'active' : undefined}
          onClick={() => setSidebarTab('hosts')}
        >
          {tr('hostsTab')}
          {(assets?.connections.length ?? 0) > 0 && <span className="count-badge">{assets?.connections.length}</span>}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={sidebarTab === 'local'}
          className={sidebarTab === 'local' ? 'active' : undefined}
          onClick={() => setSidebarTab('local')}
        >
          {tr('localDevicesTab')}
        </button>
      </div>

      <div className="connections-panel-body">
        {sidebarTab === 'hosts' ? (
          <>
            {batchMode && (
              <div className="batch-bar">
                <span>已选 {selectedBatchProfiles.length} 项</span>
                <div className="batch-actions">
                  <button
                    type="button"
                    disabled={selectedBatchProfiles.length === 0}
                    onClick={() => onBatchConnect(selectedBatchProfiles)}
                  >批量连接</button>
                  <select
                    aria-label="批量移动到分组"
                    value={batchTargetGroupId}
                    onChange={(event) => setBatchTargetGroupId(event.target.value)}
                  >
                    {groupOptions.map((opt) => (
                      <option key={opt.id} value={opt.id}>{opt.label}</option>
                    ))}
                  </select>
                  <button
                    type="button"
                    disabled={selectedBatchIds.size === 0 || !batchTargetGroupId}
                    onClick={() => {
                      void onMoveConnections([...selectedBatchIds], batchTargetGroupId)
                      setSelectedBatchIds(new Set())
                    }}
                  >移动</button>
                  <button
                    type="button"
                    className="danger"
                    disabled={selectedBatchIds.size === 0}
                    onClick={async () => {
                      if (await dialog.confirm({
                        title: `批量删除 ${selectedBatchIds.size} 个连接`,
                        message: '已建立的会话不会关闭，本地私钥文件不会被删除。',
                        confirmLabel: '确认删除',
                        danger: true,
                      })) {
                        await onBatchDelete([...selectedBatchIds])
                        setSelectedBatchIds(new Set())
                      }
                    }}
                  >删除</button>
                </div>
              </div>
            )}

            {error && <div className="inline-error" role="alert">{error}</div>}

            {groupTree.map((node) => renderGroupNode(node))}

            {(!assets || assets.connections.length === 0) && (
              <div className="empty-list">
                <div className="empty-icon"><Icon name="server" /></div>
                <h2>{t('noConnections')}</h2>
                <p>{t('noConnectionsHint')}</p>
              </div>
            )}
          </>
        ) : (
          <div className="local-devices-list">
            <div className="local-section-title">
              <span><Icon name="terminal" />{tr('localTerminal')}</span>
              <button type="button" onClick={onManageLocalProfiles}>{tr('configure')}</button>
            </div>
            <button className="local-default-button" type="button" onClick={() => onOpenLocalSession()}>
              {tr('openDefaultLocalShell')}
              <small>{defaultLocalTarget?.name ?? 'Auto'}</small>
            </button>
            {(filteredLocalShells.length > 0 || filteredLocalProfiles.length > 0) && (
              <div className="local-quick-chips">
                {filteredLocalShells.map((shell) => (
                  <button key={shell.id} type="button" onClick={() => onOpenLocalSession(shell.id, shell.name)} title={shell.executable}>
                    <span>{formatShellKindBadge(shell.shellKind)}</span>
                    {shell.name}
                  </button>
                ))}
                {filteredLocalProfiles.map((profile) => (
                  <button key={profile.id} type="button" onClick={() => onOpenLocalSession(profile.id, profile.name)} title={profile.executable}>
                    <span>{formatShellKindBadge(profile.shellKind)}</span>
                    {profile.name}
                  </button>
                ))}
              </div>
            )}

            <div className="local-section-title">
              <span><Icon name="box" />{tr('devicesAndContainers')}</span>
            </div>
            <button className="device-launcher-row" type="button" onClick={onOpenSerialModal}>
              <span className="connection-list-icon"><Icon name="plug" /></span>
              <span className="device-launcher-meta">
                <strong>{tr('openSerialConsole')}</strong>
                <small>COM / UART / Baud Rate</small>
              </span>
            </button>
            <button className="device-launcher-row" type="button" onClick={onOpenContainerModal}>
              <span className="connection-list-icon"><Icon name="box" /></span>
              <span className="device-launcher-meta">
                <strong>{tr('openContainerShell')}</strong>
                <small>Docker / Kubernetes Pod Exec</small>
              </span>
            </button>
          </div>
        )}
      </div>

      {sidebarTab === 'hosts' && (
        <form
          className="quick-connect-bar"
          onSubmit={(event) => {
            event.preventDefault()
            openQuick()
          }}
        >
          <input
            className="quick-target"
            value={quickTarget}
            onChange={(event) => setQuickTarget(event.target.value)}
            placeholder={tr('quickConnectPlaceholder')}
            aria-label={tr('quickConnect')}
          />
          <button type="submit" aria-label={tr('continueAction')} title={tr('quickConnectHint')}>
            <Icon name="chevron" />
          </button>
          {quickError && <span className="quick-error" role="alert">{quickError}</span>}
        </form>
      )}
    </aside>
  )
}

type SettingsSection = 'general' | 'terminal' | 'local' | 'shortcuts' | 'security' | 'updates' | 'logs'

function SettingsView({ currentVersion, settings, assets, detectedLocalShells, localProfiles, error, requestedSection, onSectionHandled, onChange, onAssetsChanged, onRefreshLocalShells, onLocalProfilesChanged, onOpenLocalSession, onOpenIdentities, onOpenSshKeys, onOpenSshConfigImport }: { currentVersion: string; settings: TerminalSettings; assets?: ConnectionAssetSnapshot; detectedLocalShells: DetectedLocalShell[]; localProfiles: LocalProfileSnapshot; error?: string; requestedSection?: SettingsSection; onSectionHandled?: () => void; onChange: (settings: TerminalSettings) => void; onAssetsChanged: () => Promise<void>; onRefreshLocalShells: () => Promise<void>; onLocalProfilesChanged: (snapshot: LocalProfileSnapshot) => void; onOpenLocalSession: (profileId?: string, title?: string) => void; onOpenIdentities: () => void; onOpenSshKeys: () => void; onOpenSshConfigImport: () => void }) {
  const { locale } = useI18n()
  const dialog = useDialog()
  const [section, setSection] = useState<SettingsSection>('terminal')
  const [hostKeys, setHostKeys] = useState<Awaited<ReturnType<typeof listHostKeys>>>([])
  const [message, setMessage] = useState<string>()
  const [logPath, setLogPath] = useState('')
  const [recordingAction, setRecordingAction] = useState<ShortcutAction>()
  const [shortcutError, setShortcutError] = useState<string>()
  const [globalHotkeyDraft, setGlobalHotkeyDraft] = useState(settings.globalHotkey)
  const [globalHotkeyError, setGlobalHotkeyError] = useState<string>()
  useEffect(() => {
    setGlobalHotkeyDraft(settings.globalHotkey)
  }, [settings.globalHotkey])
  const [ruleName, setRuleName] = useState('')
  const [rulePattern, setRulePattern] = useState('')
  const [ruleIsRegex, setRuleIsRegex] = useState(true)
  const [ruleCaseSensitive, setRuleCaseSensitive] = useState(false)
  const [ruleUseFg, setRuleUseFg] = useState(true)
  const [ruleFg, setRuleFg] = useState('#fb7185')
  const [ruleUseBg, setRuleUseBg] = useState(false)
  const [ruleBg, setRuleBg] = useState('#3b1824')
  const [ruleError, setRuleError] = useState<string>()
  const update = <Key extends keyof TerminalSettings>(key: Key, value: TerminalSettings[Key]) => {
    onChange(normalizeTerminalSettings({ ...settings, [key]: value }))
  }
  const updateCustomTheme = (key: keyof CustomTerminalTheme, value: string | undefined) => {
    const next = { ...(settings.customTheme ?? {}), [key]: value || undefined }
    update('customTheme', normalizeCustomTheme(next))
  }
  const applyShortcuts = useCallback((nextShortcuts: ShortcutBindings) => {
    const validation = validateShortcutBindings(nextShortcuts)
    if (validation) {
      setShortcutError(`${validation.message} (${validation.code})`)
      return
    }
    setShortcutError(undefined)
    onChange(normalizeTerminalSettings({ ...settings, shortcuts: nextShortcuts }))
  }, [onChange, settings])

  useEffect(() => {
    if (requestedSection) {
      setSection(requestedSection)
      onSectionHandled?.()
    }
  }, [onSectionHandled, requestedSection])

  useEffect(() => { if (section === 'security') void listHostKeys().then(setHostKeys); if (section === 'logs') void diagnosticsPath().then(setLogPath) }, [section])

  useEffect(() => {
    if (!recordingAction) return
    const handleRecord = (event: KeyboardEvent) => {
      event.preventDefault()
      event.stopPropagation()
      if (event.key === 'Escape') {
        setRecordingAction(undefined)
        return
      }
      const formatted = formatKeyboardEventToShortcut(event)
      if (!formatted) {
        setShortcutError('请按下包含 Ctrl 或 Alt 的有效组合键 (SHORTCUT-INVALID)')
        return
      }
      const next = { ...settings.shortcuts, [recordingAction]: formatted }
      setRecordingAction(undefined)
      applyShortcuts(next)
    }
    window.addEventListener('keydown', handleRecord, true)
    return () => window.removeEventListener('keydown', handleRecord, true)
  }, [applyShortcuts, recordingAction, settings.shortcuts])

  const previewTheme = resolveTerminalTheme(settings)
  const exportAssets = async () => { const path = await save({ defaultPath: 'terminalt-connections.json', filters: [{ name: 'JSON', extensions: ['json'] }] }); if (!path) return; const result = await exportConnectionAssets(path); setMessage(`已导出 ${result.connections} 个连接、${result.groups} 个分组到 ${result.path}`) }
  const importAssets = async () => { const path = await open({ multiple: false, filters: [{ name: 'JSON', extensions: ['json'] }] }); if (!path) return; const result = await importConnectionAssets(path); await onAssetsChanged(); setMessage(`已导入 ${result.connections} 个连接；重名 ${result.duplicateNames}，重建 ID ${result.regeneratedIds}`) }
  return (
    <section className="settings-layout">
      <aside className="settings-sidebar">
        <header className="panel-header">
          <div><span className="eyebrow">PREFERENCES</span><h1>{t('settings')}</h1></div>
        </header>
        <div className="settings-nav-group">
          <div className="settings-nav-group-label">{t('settingsGroupPreferences')}</div>
          <button className={section === 'general' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('general')}><Icon name="settings" />{t('generalSettings')}</button>
          <button className={section === 'terminal' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('terminal')}><Icon name="terminal" />{t('terminalSettings')}</button>
          <button className={section === 'local' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('local')}><Icon name="sliders" />{t('localSettings')}</button>
          <button className={section === 'shortcuts' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('shortcuts')}><Icon name="command" />{t('shortcutsSettings')}</button>
        </div>
        <div className="settings-nav-group">
          <div className="settings-nav-group-label">{t('settingsGroupSecurity')}</div>
          <button className={section === 'security' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('security')}><Icon name="shield" />{t('securitySettings')}</button>
        </div>
        <div className="settings-nav-group">
          <div className="settings-nav-group-label">{t('settingsGroupSystem')}</div>
          <button className={section === 'updates' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('updates')}><Icon name="download" />{t('updatesSettings')}</button>
          <button className={section === 'logs' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('logs')}><Icon name="log" />{t('logsSettings')}</button>
        </div>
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
          <SettingControl label="字号" hint="10～32 px（支持单窗格 Ctrl+滚轮 缩放）"><input type="number" min="10" max="32" value={settings.fontSize} onChange={(event) => update('fontSize', Number(event.target.value))} /></SettingControl>
          <SettingControl label="行高" hint="1.0～2.0"><input type="number" min="1" max="2" step="0.1" value={settings.lineHeight} onChange={(event) => update('lineHeight', Number(event.target.value))} /></SettingControl>
          <SettingControl label="终端主题" hint="内置 6 套终端配色，可下方微调调色板"><select value={settings.theme} onChange={(event) => update('theme', event.target.value as TerminalSettings['theme'])}>{terminalThemeOptions.map((item) => <option key={item.id} value={item.id}>{item.label}</option>)}</select></SettingControl>
          <SettingControl label="自定义调色板" hint="覆盖当前主题的背景、前景、光标或选区色">
            <div className="custom-theme-controls">
              <label title="背景色"><span>背景</span><input type="color" value={previewTheme.background ?? '#050b15'} onChange={(event) => updateCustomTheme('background', event.target.value)} /></label>
              <label title="前景色"><span>前景</span><input type="color" value={previewTheme.foreground ?? '#d9e5f5'} onChange={(event) => updateCustomTheme('foreground', event.target.value)} /></label>
              <label title="光标色"><span>光标</span><input type="color" value={previewTheme.cursor ?? '#5f8cff'} onChange={(event) => updateCustomTheme('cursor', event.target.value)} /></label>
              <button type="button" disabled={!settings.customTheme} onClick={() => update('customTheme', undefined)}>重置</button>
            </div>
          </SettingControl>
          <SettingControl label="光标形状" hint="块、竖线或下划线"><select value={settings.cursorStyle} onChange={(event) => update('cursorStyle', event.target.value as TerminalSettings['cursorStyle'])}><option value="block">块</option><option value="bar">竖线</option><option value="underline">下划线</option></select></SettingControl>
          <SettingControl label="光标闪烁" hint="应用到全部会话"><input type="checkbox" checked={settings.cursorBlink} onChange={(event) => update('cursorBlink', event.target.checked)} /></SettingControl>
          <SettingControl label="滚动缓冲" hint="1,000～100,000 行"><input type="number" min="1000" max="100000" step="1000" value={settings.scrollback} onChange={(event) => update('scrollback', Number(event.target.value))} /></SettingControl>
          <SettingControl label="选中自动复制" hint="鼠标选区完成时自动写入剪贴板"><input type="checkbox" checked={settings.copyOnSelect} onChange={(event) => update('copyOnSelect', event.target.checked)} /></SettingControl>
          <SettingControl label="鼠标右键行为" hint="直接粘贴仍受多行/超长安全粘贴保护"><select value={settings.rightClickAction} onChange={(event) => update('rightClickAction', event.target.value as TerminalSettings['rightClickAction'])}><option value="menu">打开上下文菜单</option><option value="paste">直接粘贴剪贴板</option></select></SettingControl>
          <SettingControl label="中键点击粘贴" hint="按下鼠标滚轮中键粘贴到当前终端"><input type="checkbox" checked={settings.middleClickPaste} onChange={(event) => update('middleClickPaste', event.target.checked)} /></SettingControl>
          <SettingControl label="Bell 响铃提醒" hint="收到终端 Bell 字符时触发工作区提醒"><input type="checkbox" checked={settings.bellNotificationEnabled} onChange={(event) => update('bellNotificationEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label="长任务完成提醒" hint="长耗时指令静默完成后提示并标记后台标签"><input type="checkbox" checked={settings.longTaskNotificationEnabled} onChange={(event) => update('longTaskNotificationEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label="长任务提醒阈值（秒）" hint="3～3600 秒"><input type="number" min="3" max="3600" disabled={!settings.longTaskNotificationEnabled} value={settings.longTaskThresholdSeconds} onChange={(event) => update('longTaskThresholdSeconds', Number(event.target.value))} /></SettingControl>
        </div>
        <div className="settings-card highlight-rules-card">
          <div className="highlight-rules-header">
            <div>
              <strong>终端关键字高亮规则</strong>
              <span>按正则或文本实时着重标记日志关键字（仅作用于普通终端缓冲）</span>
            </div>
          </div>
          {ruleError && <div className="settings-error" role="alert">{ruleError}</div>}
          <div className="highlight-rule-form">
            <input value={ruleName} onChange={(e) => setRuleName(e.target.value)} placeholder="规则名称（如 ERROR）" />
            <input value={rulePattern} onChange={(e) => setRulePattern(e.target.value)} placeholder="匹配文本或正则（如 ERROR|FATAL）" />
            <label><input type="checkbox" checked={ruleIsRegex} onChange={(e) => setRuleIsRegex(e.target.checked)} />正则</label>
            <label><input type="checkbox" checked={ruleCaseSensitive} onChange={(e) => setRuleCaseSensitive(e.target.checked)} />区分大小写</label>
            <label><input type="checkbox" checked={ruleUseFg} onChange={(e) => setRuleUseFg(e.target.checked)} />前景<input type="color" disabled={!ruleUseFg} value={ruleFg} onChange={(e) => setRuleFg(e.target.value)} /></label>
            <label><input type="checkbox" checked={ruleUseBg} onChange={(e) => setRuleUseBg(e.target.checked)} />背景<input type="color" disabled={!ruleUseBg} value={ruleBg} onChange={(e) => setRuleBg(e.target.value)} /></label>
            <button
              type="button"
              onClick={() => {
                const candidate: TerminalHighlightRule = {
                  id: crypto.randomUUID(),
                  name: ruleName.trim(),
                  pattern: rulePattern,
                  isRegex: ruleIsRegex,
                  caseSensitive: ruleCaseSensitive,
                  foreground: ruleUseFg ? ruleFg : undefined,
                  background: ruleUseBg ? ruleBg : undefined,
                  enabled: true,
                }
                const err = validateHighlightRule(candidate)
                if (err) {
                  setRuleError(err)
                  return
                }
                setRuleError(undefined)
                update('highlightRules', [...settings.highlightRules, candidate])
                setRuleName('')
                setRulePattern('')
              }}
            >
              添加规则
            </button>
          </div>
          {settings.highlightRules.length > 0 && (
            <div className="highlight-rule-list">
              {settings.highlightRules.map((rule) => (
                <div className="highlight-rule-item" key={rule.id}>
                  <input
                    type="checkbox"
                    checked={rule.enabled}
                    aria-label={`启用高亮规则 ${rule.name}`}
                    onChange={(e) =>
                      update(
                        'highlightRules',
                        settings.highlightRules.map((r) => (r.id === rule.id ? { ...r, enabled: e.target.checked } : r)),
                      )
                    }
                  />
                  <strong>{rule.name}</strong>
                  <code style={{ color: rule.foreground, backgroundColor: rule.background }}>{rule.pattern}</code>
                  <small>{rule.isRegex ? '正则' : '文本'}{rule.caseSensitive ? ' · 大小写敏感' : ''}</small>
                  <button
                    type="button"
                    className="danger"
                    onClick={() =>
                      update(
                        'highlightRules',
                        settings.highlightRules.filter((r) => r.id !== rule.id),
                      )
                    }
                  >
                    删除
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
        <div className={`terminal-settings-preview terminal-theme-${settings.theme}`} style={{ fontFamily: settings.fontFamily, fontSize: settings.fontSize, lineHeight: settings.lineHeight, backgroundColor: previewTheme.background, color: previewTheme.foreground }}><span>terminalt@preview</span> $ echo "设置预览"<br /><strong>设置预览</strong><i className={`preview-cursor ${settings.cursorBlink ? 'blink' : ''}`} style={{ backgroundColor: previewTheme.cursor }} /></div>
        <div className="architecture-note">
          <Icon name="server" />
          <div>
            <strong>设置已自动保存</strong>
            <span>终端设置保存在本机，不包含服务器或凭据信息。</span>
          </div>
        </div>
        </>}
        {section === 'local' && (
          <LocalProfilesSettings
            detectedShells={detectedLocalShells}
            snapshot={localProfiles}
            onRefreshShells={onRefreshLocalShells}
            onSnapshotChanged={onLocalProfilesChanged}
            onOpenLocalSession={onOpenLocalSession}
          />
        )}
        {section === 'shortcuts' && <>
        <header>
          <span className="eyebrow">KEYBINDINGS</span>
          <h2>快捷键与冲突保护</h2>
          <p>禁止覆盖 Ctrl+C / Ctrl+W / Ctrl+R 等常用 Shell 控制键，防止工作区误拦截终端输入。</p>
        </header>
        {shortcutError && <div className="settings-error" role="alert">{shortcutError}</div>}
        <div className="settings-card">
          <SettingControl label="终端按键优先" hint="焦点位于终端内时，将非 Shift/Alt 控制键优先发送给远端 Shell">
            <input type="checkbox" checked={settings.terminalPriorityShortcuts} onChange={(event) => update('terminalPriorityShortcuts', event.target.checked)} />
          </SettingControl>
          {getShortcutActionMeta(locale).map((meta) => {
            const recording = recordingAction === meta.action
            return (
              <div className="setting-row" key={meta.action}>
                <span className="setting-icon"><Icon name="key" /></span>
                <div><strong>{meta.label}</strong><span>{meta.hint}</span></div>
                <div className="shortcut-recorder">
                  <kbd>{settings.shortcuts[meta.action]}</kbd>
                  <button
                    type="button"
                    className={recording ? 'recording' : undefined}
                    onClick={() => { setShortcutError(undefined); setRecordingAction(recording ? undefined : meta.action) }}
                  >
                    {recording ? (locale === 'en-US' ? 'Press key... (Esc)' : '请按键… (Esc 取消)') : (locale === 'en-US' ? 'Edit' : '修改')}
                  </button>
                </div>
              </div>
            )
          })}
        </div>
        <div className="settings-actions-card shortcut-reset-row">
          <button type="button" onClick={() => { setRecordingAction(undefined); applyShortcuts({ ...defaultShortcutBindings }) }}>恢复默认快捷键</button>
        </div>
        </>}
        {section === 'general' && <><header><span className="eyebrow">GENERAL</span><h2>{t('generalSettings')}</h2><p>{t('desktopIntegrationDesc')}</p></header><div className="settings-card">
          <SettingControl label={t('language')} hint={t('languageHint')}>
            <select
              aria-label={t('language')}
              value={settings.language}
              onChange={(event) => {
                const nextLocale = event.target.value as AppLocale
                setLocale(nextLocale)
                update('language', nextLocale)
              }}
            >
              <option value="zh-CN">{t('simplifiedChinese')}</option>
              <option value="en-US">{t('englishUS')}</option>
            </select>
          </SettingControl>
          <SettingControl label={t('minimizeToTray')} hint={t('minimizeToTrayHint')}><input type="checkbox" checked={settings.minimizeToTray} onChange={(event) => update('minimizeToTray', event.target.checked)} /></SettingControl>
          <SettingControl label={t('globalHotkeyEnabled')} hint={t('globalHotkeyEnabledHint')}><input type="checkbox" checked={settings.globalHotkeyEnabled} onChange={(event) => update('globalHotkeyEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label={t('globalHotkeyLabel')} hint={t('globalHotkeyHint')}>
            <div className="path-setting">
              <input
                type="text"
                disabled={!settings.globalHotkeyEnabled}
                value={globalHotkeyDraft}
                onChange={(event) => setGlobalHotkeyDraft(event.target.value)}
                onBlur={() => {
                  const normalized = normalizeShortcut(globalHotkeyDraft)
                  if (!normalized || RESERVED_SHELL_SHORTCUTS.has(normalized)) {
                    setGlobalHotkeyError(t('shortcutInvalid'))
                    setGlobalHotkeyDraft(settings.globalHotkey)
                    return
                  }
                  setGlobalHotkeyError(undefined)
                  setGlobalHotkeyDraft(normalized)
                  update('globalHotkey', normalized)
                }}
              />
            </div>
            {globalHotkeyError && <span className="inline-error">{globalHotkeyError}</span>}
          </SettingControl>
          <SettingControl label={t('quakeModeEnabled')} hint={t('quakeModeEnabledHint')}><input type="checkbox" checked={settings.quakeModeEnabled} onChange={(event) => update('quakeModeEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label="关闭会话确认" hint="连接中的标签关闭前提示"><input type="checkbox" checked={settings.confirmCloseSession} onChange={(event) => update('confirmCloseSession', event.target.checked)} /></SettingControl>
          <SettingControl label="连接超时" hint="5～60 秒，新会话生效"><input type="number" min="5" max="60" value={settings.connectionTimeoutSeconds} onChange={(event) => update('connectionTimeoutSeconds', Number(event.target.value))} /></SettingControl>
          <SettingControl label="SSH Keepalive" hint="新会话和手动重连时生效"><input type="checkbox" checked={settings.keepaliveEnabled} onChange={(event) => update('keepaliveEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label="Keepalive 间隔" hint="5～300 秒"><input type="number" min="5" max="300" disabled={!settings.keepaliveEnabled} value={settings.keepaliveSeconds} onChange={(event) => update('keepaliveSeconds', Number(event.target.value))} /></SettingControl>
          <SettingControl label="自动重连" hint="仅对已保存连接的可重试意外断线生效，默认关闭"><input type="checkbox" checked={settings.autoReconnectEnabled} onChange={(event) => update('autoReconnectEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label="最大重连次数" hint="1～10 次，达到上限后转为手动处理"><input type="number" min="1" max="10" disabled={!settings.autoReconnectEnabled} value={settings.autoReconnectMaxAttempts} onChange={(event) => update('autoReconnectMaxAttempts', Number(event.target.value))} /></SettingControl>
          <SettingControl label="重连基础退避" hint="1～30 秒，按 1×、2×、4× 指数增长"><input type="number" min="1" max="30" disabled={!settings.autoReconnectEnabled} value={settings.autoReconnectBaseDelaySeconds} onChange={(event) => update('autoReconnectBaseDelaySeconds', Number(event.target.value))} /></SettingControl>
          <SettingControl label="默认下载目录" hint="目录必须存在并可写"><div className="path-setting"><input readOnly value={settings.defaultDownloadDirectory} /><button type="button" onClick={async () => { const path = await open({ directory: true, multiple: false, defaultPath: settings.defaultDownloadDirectory }); if (path) update('defaultDownloadDirectory', path) }}>选择</button></div></SettingControl>
          <SettingControl label="SFTP 最大并发传输数" hint="1～8 个跨会话并发传输任务"><input type="number" min="1" max="8" value={settings.transferMaxConcurrency} onChange={(event) => update('transferMaxConcurrency', Number(event.target.value))} /></SettingControl>
          <SettingControl label="默认单任务限速 (KB/s)" hint="0 表示不限速；传输中可按任务单独调整"><input type="number" min="0" max="1000000" step="128" value={settings.transferBandwidthLimitKbps} onChange={(event) => update('transferBandwidthLimitKbps', Number(event.target.value))} /></SettingControl>
          <SettingControl label="外部编辑器命令" hint="留空使用系统默认程序；如 code 或完整 .exe 路径"><input type="text" maxLength={512} placeholder="留空使用系统默认编辑器" value={settings.externalEditorCommand} onChange={(event) => update('externalEditorCommand', event.target.value)} /></SettingControl>
        </div></>}
        {section === 'security' && <><header><span className="eyebrow">SECURITY & DATA</span><h2>历史、主机指纹与数据迁移</h2><p>导出不包含密码、口令、私钥内容或凭据引用。</p></header><div className="settings-card settings-actions-card">
          <button type="button" onClick={() => void exportAssets()}>导出连接配置</button><button type="button" onClick={() => void importAssets()}>导入连接配置</button>
          <button type="button" onClick={onOpenSshConfigImport}>导入 ~/.ssh/config</button>
          <button type="button" onClick={onOpenIdentities}>管理凭据模板（{assets?.identities?.length ?? 0}）</button>
          <button type="button" onClick={onOpenSshKeys}>SSH 密钥生成与公钥部署</button>
          <button type="button" onClick={() => { void dialog.confirm({ title: '清除快速连接历史', message: '将清空最近快速连接记录，不影响已保存连接。', confirmLabel: '确认清除', danger: true }).then((ok) => { if (ok) void clearRecentTargets().then(onAssetsChanged) }) }}>清除最近历史（{assets?.recentTargets.length ?? 0}）</button>
          <button className="danger" type="button" onClick={() => { void dialog.confirm({ title: '清除全部主机指纹', message: '清除后下次连接所有服务器都需要重新核对并确认主机密钥指纹。', confirmLabel: '确认清除', danger: true }).then((ok) => { if (ok) void clearHostKeys().then(() => setHostKeys([])) }) }}>清除全部指纹</button>
        </div><div className="settings-records">{hostKeys.map((record) => <div key={`${record.host}:${record.port}`}><strong>{record.host}:{record.port}</strong><span>{record.algorithm} · {record.fingerprintSha256} · {new Date(record.trustedAt).toLocaleString()}</span><button type="button" onClick={() => void deleteHostKey(record.host, record.port).then(() => listHostKeys().then(setHostKeys))}>删除</button></div>)}</div></>}
        {section === 'updates' && <UpdateSettings currentVersion={currentVersion} settings={settings} onChange={onChange} />}
        {section === 'logs' && <><header><span className="eyebrow">DIAGNOSTICS</span><h2>诊断日志</h2><p>保留 7 天、最多 10 MB；不记录终端正文、密码或私钥内容。</p></header><div className="settings-card settings-actions-card"><span className="log-path">{logPath}</span><button type="button" onClick={() => void navigator.clipboard.writeText(logPath)}>复制日志位置</button><button type="button" onClick={async () => { const path = await save({ defaultPath: 'terminalt-diagnostics.log' }); if (path) setMessage(`已导出 ${(await exportDiagnostics(path)).files} 个日志文件`) }}>导出脱敏日志</button><button className="danger" type="button" onClick={() => { void dialog.confirm({ title: '清除诊断日志', message: '将删除全部本地脱敏诊断日志文件。', confirmLabel: '确认清除', danger: true }).then((ok) => { if (ok) void clearDiagnostics().then(() => setMessage('诊断日志已清除')) }) }}>清除日志</button></div></>}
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
