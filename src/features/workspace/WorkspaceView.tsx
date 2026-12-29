import { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react'
import { save } from '@tauri-apps/plugin-dialog'
import { Icon } from '../../components/Icon'
import { DropdownMenu, MenuDivider, MenuItem, MenuSection } from '../../components/DropdownMenu'
import { ENVIRONMENT_TAG_META, type ConnectionAssetSnapshot } from '../../domain/connection/types'
import { resolveDefaultLocalTarget, type DetectedLocalShell, type LocalProfileSnapshot } from '../../domain/local/types'
import type { QuickCommandSnapshot, SessionLogFormat, SessionLogStatus } from '../../domain/operations/types'
import { leafNodes, type PaneNode, type RestorableSessionRef, type WorkspaceTab } from '../../domain/workspace/types'
import type { TerminalSettings } from '../../domain/terminal/settings'
import {
  exportSessionScrollback,
  listSessionLogs,
  normalizeCommandError,
  startSessionLog,
  stopSessionLog,
  writeSession,
} from '../../lib/ipc'
import type { ManagedSession } from '../sessions/useSessionController'
const SftpPanel = lazy(() =>
  import('../sftp/SftpPanel').then((module) => ({ default: module.SftpPanel })),
)
const TerminalView = lazy(() =>
  import('../terminal/TerminalView').then((module) => ({ default: module.TerminalView })),
)
const OperationsPanel = lazy(() =>
  import('../operations/OperationsPanel').then((module) => ({ default: module.OperationsPanel })),
)
import { t, useI18n } from '../../lib/i18n'
import {
  connectedPaneIdsForTab,
  newlyAttachedSftpPanes,
  reconcileSyncBroadcast,
  reconcileZoomedPane,
  type SyncBroadcastState,
} from './viewState'

interface WorkspaceToast {
  id: string
  sessionId: string
  tabId?: string
  paneId?: string
  title: string
  body: string
  kind: 'bell' | 'task-done' | 'info'
  actionLabel?: string
  action?: () => void
}

interface WorkspaceViewProps {
  tabs: WorkspaceTab[]
  activeTabId?: string
  sessionsByPane: Record<string, string>
  sessions: ManagedSession[]
  assets?: ConnectionAssetSnapshot
  detectedLocalShells: DetectedLocalShell[]
  localProfiles?: LocalProfileSnapshot
  recentlyClosedCount: number
  settings: TerminalSettings
  error?: string
  warning?: string
  onNewConnection: () => void
  onStartLocalSession: (profileId?: string, title?: string) => void
  onOpenSerialModal?: () => void
  onOpenContainerModal?: () => void
  onOpenCommandPalette?: () => void
  onOpenSshConfigImport?: () => void
  onActivateTab: (tabId: string) => void
  onActivatePane: (tabId: string, paneId: string) => void
  onSplit: (direction: 'horizontal' | 'vertical') => void
  onClosePane: (tabId: string, paneId: string) => void
  onCloseTab: (tabId: string) => void
  onResizeSplit: (tabId: string, splitId: string, ratio: number) => void
  onSwapPanes?: (tabId: string, paneIdA: string, paneIdB: string) => void
  onReorderTab: (fromId: string, toId: string) => void
  onRestorePane: (tabId: string, paneId: string, reference: RestorableSessionRef) => void
  onDuplicateConnection: (reference: RestorableSessionRef) => void
  onRestoreRecentlyClosed: () => void
  onApplyTemplate: (panes: 1 | 2 | 4) => void
  onReconnectSession: (sessionId: string) => void
  onCancelAutoReconnect: (sessionId: string) => void
  onOpenNavigation: () => void
  operationsOpen: boolean
  onToggleOperations: () => void
  onCloseOperations: () => void
  sftpToggleSignal?: number
  zoomToggleSignal?: number
  fullscreen?: boolean
  onToggleFullscreen?: () => void
  isDetachedWindow?: boolean
  onDetachTab?: (tabId: string) => void
  onMergeToMain?: () => void
  onOpenCastPlayer?: (path?: string) => void
  onQuickCommandsChanged?: (snapshot: QuickCommandSnapshot) => void
}

export function WorkspaceView(props: WorkspaceViewProps) {
  const { locale, t } = useI18n()
  const [sftpPanes, setSftpPanes] = useState<Set<string>>(() => new Set())
  const [remoteCwdBySession, setRemoteCwdBySession] = useState<Record<string, string>>({})
  const [boundaryNotice, setBoundaryNotice] = useState<string>()
  const seenSessionsByPane = useRef<Record<string, string>>({})
  const [draggedTabId, setDraggedTabId] = useState<string>()
  const [draggedPaneId, setDraggedPaneId] = useState<string>()
  const [dropTargetPaneId, setDropTargetPaneId] = useState<string>()
  const [zoomedPaneByTab, setZoomedPaneByTab] = useState<Record<string, string>>({})
  const lastSftpSignal = useRef(props.sftpToggleSignal ?? 0)
  const lastZoomSignal = useRef(props.zoomToggleSignal ?? 0)

  const [syncBroadcast, setSyncBroadcast] = useState<SyncBroadcastState | undefined>(undefined)
  const [sessionLogs, setSessionLogs] = useState<SessionLogStatus[]>([])
  const [toasts, setToasts] = useState<WorkspaceToast[]>([])
  const [unreadAlertTabs, setUnreadAlertTabs] = useState<Set<string>>(() => new Set())
  const scrollbackExporters = useRef<Record<string, () => string>>({})
  const dimensionsBySession = useRef<Record<string, { columns: number; rows: number }>>({})

  const activeTab = props.tabs.find((tab) => tab.id === props.activeTabId) ?? props.tabs[0]
  const activeSessionId = activeTab ? props.sessionsByPane[activeTab.activePaneId] : undefined
  const activeSession = props.sessions.find((session) => session.id === activeSessionId)
  const activeIsLocal = activeSession?.backend === 'localPty'
  const activeIsSerial = activeSession?.backend === 'serial'
  const activeIsNonSsh = activeIsLocal || activeIsSerial
  const activeTabPaneCount = activeTab ? leafNodes(activeTab.root).length : 0
  const zoomedPaneId = activeTab ? zoomedPaneByTab[activeTab.id] : undefined
  const activeLeaf = activeTab ? leafNodes(activeTab.root).find((leaf) => leaf.id === activeTab.activePaneId) : undefined
  const activeProfile = activeLeaf?.sessionRef?.connectionId
    ? props.assets?.connections.find((candidate) => candidate.id === activeLeaf.sessionRef?.connectionId)
    : undefined

  const activeTabConnectedPaneIds = useMemo(
    () => connectedPaneIdsForTab(activeTab, props.sessionsByPane, props.sessions),
    [activeTab, props.sessions, props.sessionsByPane],
  )

  const refreshSessionLogs = useCallback(async () => {
    try {
      const active = await listSessionLogs()
      setSessionLogs(active)
    } catch {
      // ignore transient errors when previewing
    }
  }, [])

  useEffect(() => {
    void refreshSessionLogs()
  }, [refreshSessionLogs, props.sessions.length])

  useEffect(() => {
    const newlyAttached = newlyAttachedSftpPanes(seenSessionsByPane.current, props.sessionsByPane, props.sessions)
    seenSessionsByPane.current = { ...props.sessionsByPane }
    if (newlyAttached.length > 0) {
      setSftpPanes((current) => new Set([...current, ...newlyAttached]))
    }
  }, [props.sessions, props.sessionsByPane])

  useEffect(() => {
    setBoundaryNotice(undefined)
  }, [activeSessionId])

  useEffect(() => {
    if (activeTab?.id) {
      setUnreadAlertTabs((current) => {
        if (!current.has(activeTab.id)) return current
        const next = new Set(current)
        next.delete(activeTab.id)
        return next
      })
    }
  }, [activeTab?.id])

  useEffect(() => {
    setSyncBroadcast((current) =>
      reconcileSyncBroadcast(current, activeTab, props.sessionsByPane, props.sessions),
    )
  }, [activeTab, props.sessions, props.sessionsByPane])

  useEffect(() => {
    setZoomedPaneByTab((current) => reconcileZoomedPane(current, activeTab))
  }, [activeTab])

  useEffect(() => {
    const signal = props.zoomToggleSignal ?? 0
    if (signal === lastZoomSignal.current) return
    lastZoomSignal.current = signal
    if (!activeTab || leafNodes(activeTab.root).length < 2) return
    setZoomedPaneByTab((current) => {
      const next = { ...current }
      if (next[activeTab.id] === activeTab.activePaneId) delete next[activeTab.id]
      else next[activeTab.id] = activeTab.activePaneId
      return next
    })
  }, [activeTab, props.zoomToggleSignal])

  useEffect(() => {
    if (!syncBroadcast) return
    const onBlur = () => {
      setSyncBroadcast((current) => (current ? { ...current, blurReminder: true } : undefined))
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        setSyncBroadcast(undefined)
      }
    }
    window.addEventListener('blur', onBlur)
    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('blur', onBlur)
      window.removeEventListener('keydown', onKeyDown)
    }
  }, [syncBroadcast])

  useEffect(() => {
    const signal = props.sftpToggleSignal ?? 0
    if (signal === lastSftpSignal.current) return
    lastSftpSignal.current = signal
    if (!activeSessionId || !activeTab) return
    if (activeIsSerial) {
      setBoundaryNotice(locale === 'en-US' ? 'Serial sessions do not support SFTP (SERIAL-UNSUPPORTED)' : '串口会话不支持 SFTP 文件管理（SERIAL-UNSUPPORTED）')
      return
    }
    if (activeIsLocal) {
      setBoundaryNotice(locale === 'en-US' ? 'Local sessions do not support SFTP (LOCAL-PTY-UNSUPPORTED)' : '本地终端会话不支持 SFTP 文件管理（LOCAL-PTY-UNSUPPORTED）')
      return
    }
    setSftpPanes((current) => {
      const next = new Set(current)
      if (next.has(activeTab.activePaneId)) next.delete(activeTab.activePaneId); else next.add(activeTab.activePaneId)
      return next
    })
  }, [props.sftpToggleSignal, activeIsLocal, activeIsSerial, activeSessionId, activeTab, locale])

  const pushToast = useCallback((toast: Omit<WorkspaceToast, 'id'>) => {
    const id = crypto.randomUUID()
    setToasts((current) => [{ ...toast, id }, ...current].slice(0, 4))
    window.setTimeout(() => {
      setToasts((current) => current.filter((item) => item.id !== id))
    }, 8000)
  }, [])

  const handleTerminalNotification = useCallback(
    (notice: { sessionId: string; kind: 'bell' | 'task-done'; durationSeconds?: number }) => {
      const session = props.sessions.find((s) => s.id === notice.sessionId)
      const ownerTab = props.tabs.find((tab) =>
        leafNodes(tab.root).some((leaf) => props.sessionsByPane[leaf.id] === notice.sessionId),
      )
      const ownerLeaf = ownerTab
        ? leafNodes(ownerTab.root).find((leaf) => props.sessionsByPane[leaf.id] === notice.sessionId)
        : undefined
      const title = session?.title ?? '终端会话'
      const body =
        notice.kind === 'bell'
          ? '终端触发 Bell 响铃提醒'
          : `命令执行已静默完成（耗时约 ${notice.durationSeconds ?? 0} 秒）`

      if (ownerTab && ownerTab.id !== activeTab?.id) {
        setUnreadAlertTabs((current) => new Set([...current, ownerTab.id]))
      }

      pushToast({
        sessionId: notice.sessionId,
        tabId: ownerTab?.id,
        paneId: ownerLeaf?.id,
        title,
        body,
        kind: notice.kind,
        actionLabel: ownerTab && ownerLeaf ? '定位会话' : undefined,
        action:
          ownerTab && ownerLeaf
            ? () => {
                props.onActivateTab(ownerTab.id)
                props.onActivatePane(ownerTab.id, ownerLeaf.id)
              }
            : undefined,
      })

      if (
        (document.hidden || !document.hasFocus())
        && typeof Notification !== 'undefined'
        && Notification.permission === 'granted'
      ) {
        new Notification(`TerminalT · ${title}`, { body })
      }
    },
    [activeTab?.id, props, pushToast],
  )

  const toggleSyncBroadcast = () => {
    if (!activeTab) return
    if (syncBroadcast && syncBroadcast.tabId === activeTab.id) {
      setSyncBroadcast(undefined)
      return
    }
    if (activeTabConnectedPaneIds.length < 2) {
      setBoundaryNotice('当前标签页需要至少 2 个已连接窗格才能开启同步键入广播')
      return
    }
    setSyncBroadcast({
      tabId: activeTab.id,
      paneIds: activeTabConnectedPaneIds,
      blurReminder: false,
    })
  }

  const togglePaneInBroadcast = (paneId: string) => {
    setSyncBroadcast((current) => {
      if (!current) return undefined
      const exists = current.paneIds.includes(paneId)
      const nextIds = exists
        ? current.paneIds.filter((id) => id !== paneId)
        : [...current.paneIds, paneId]
      if (nextIds.length < 2) return undefined
      return { ...current, paneIds: nextIds }
    })
  }

  const sendSyncInput = useCallback(
    (input: string) => {
      if (!syncBroadcast) return
      const targetSessionIds = syncBroadcast.paneIds
        .map((paneId) => props.sessionsByPane[paneId])
        .filter((sid): sid is string => Boolean(sid))
      if (targetSessionIds.length === 0) return
      void Promise.allSettled(targetSessionIds.map((sid) => writeSession(sid, input)))
    },
    [props.sessionsByPane, syncBroadcast],
  )

  const logsBySession = useMemo(() => {
    const map = new Map<string, { plain?: SessionLogStatus; cast?: SessionLogStatus }>()
    for (const log of sessionLogs) {
      if (!log.active) continue
      const entry = map.get(log.sessionId) ?? {}
      if (log.format === 'plain-text') entry.plain = log
      else entry.cast = log
      map.set(log.sessionId, entry)
    }
    return map
  }, [sessionLogs])

  const toggleSessionLogging = async (format: SessionLogFormat) => {
    if (!activeSession) return
    const existing = format === 'plain-text'
      ? logsBySession.get(activeSession.id)?.plain
      : logsBySession.get(activeSession.id)?.cast

    if (existing) {
      try {
        const stopped = await stopSessionLog(activeSession.id, format)
        await refreshSessionLogs()
        if (format === 'asciinema-cast') {
          pushToast({
            sessionId: activeSession.id,
            title: activeSession.title,
            body: `已完成 .cast 录制（${stopped.eventCount} 个事件）`,
            kind: 'info',
            actionLabel: props.onOpenCastPlayer ? '立即回放' : undefined,
            action: props.onOpenCastPlayer ? () => props.onOpenCastPlayer?.(stopped.path) : undefined,
          })
        } else {
          setBoundaryNotice(`已停止会话日志：${stopped.path}`)
        }
      } catch (cause) {
        setBoundaryNotice(normalizeCommandError(cause).message)
      }
      return
    }

    const safeTitle = activeSession.title.replace(/[^a-zA-Z0-9._-]+/g, '-').slice(0, 32) || 'session'
    const ext = format === 'plain-text' ? 'log' : 'cast'
    const path = await save({ defaultPath: `terminalt-${safeTitle}.${ext}` })
    if (!path) return
    const dims = dimensionsBySession.current[activeSession.id] ?? { columns: 80, rows: 24 }
    try {
      await startSessionLog({
        sessionId: activeSession.id,
        format,
        path,
        stripAnsi: format === 'plain-text',
        columns: dims.columns,
        rows: dims.rows,
        title: activeSession.title,
      })
      await refreshSessionLogs()
      setBoundaryNotice(undefined)
    } catch (cause) {
      setBoundaryNotice(normalizeCommandError(cause).message)
    }
  }

  const exportActiveScrollback = async () => {
    if (!activeSession) return
    const exporter = scrollbackExporters.current[activeSession.id]
    if (!exporter) return
    const content = exporter()
    const safeTitle = activeSession.title.replace(/[^a-zA-Z0-9._-]+/g, '-').slice(0, 32) || 'session'
    const path = await save({ defaultPath: `terminalt-${safeTitle}-scrollback.log` })
    if (!path) return
    try {
      const summary = await exportSessionScrollback(path, content)
      setBoundaryNotice(`已导出 ${summary.lineCount} 行回滚缓冲至 ${summary.path}`)
    } catch (cause) {
      setBoundaryNotice(normalizeCommandError(cause).message)
    }
  }

  const toggleSftp = () => {
    if (!activeSessionId || !activeTab) return
    if (activeIsSerial) {
      setBoundaryNotice(locale === 'en-US' ? 'Serial sessions do not support SFTP (SERIAL-UNSUPPORTED)' : '串口会话不支持 SFTP 文件管理（SERIAL-UNSUPPORTED）')
      return
    }
    if (activeIsLocal) {
      setBoundaryNotice(locale === 'en-US' ? 'Local sessions do not support SFTP (LOCAL-PTY-UNSUPPORTED)' : '本地终端会话不支持 SFTP 文件管理（LOCAL-PTY-UNSUPPORTED）')
      return
    }
    setSftpPanes((current) => {
      const next = new Set(current)
      if (next.has(activeTab.activePaneId)) next.delete(activeTab.activePaneId); else next.add(activeTab.activePaneId)
      return next
    })
  }

  const toggleZoomPane = (paneId?: string) => {
    if (!activeTab || activeTabPaneCount < 2) return
    const targetId = paneId ?? activeTab.activePaneId
    setZoomedPaneByTab((current) => {
      const next = { ...current }
      if (next[activeTab.id] === targetId) delete next[activeTab.id]
      else next[activeTab.id] = targetId
      return next
    })
  }

  const defaultLocal = resolveDefaultLocalTarget(props.detectedLocalShells, props.localProfiles)
  const activeLogs = activeSessionId ? logsBySession.get(activeSessionId) : undefined

  return (
    <section className={`workspace${props.fullscreen ? ' fullscreen-focus' : ''}`} aria-label={t('workspaceTitle')}>
      <header className="workspace-toolbar">
        <div className="workspace-heading">
          {!props.isDetachedWindow && (
            <button className="workspace-menu-button" type="button" aria-label={locale === 'en-US' ? 'Open Navigation' : '打开应用菜单'} title={locale === 'en-US' ? 'Open Navigation' : '打开应用菜单'} onClick={props.onOpenNavigation}><Icon name="menu" /></button>
          )}
          <div>
            <span className="workspace-context">
              {activeSession?.title ?? activeTab?.title ?? t('workspaceTitle')}
              {props.isDetachedWindow && <span className="detached-badge">{t('detachedWindowBadge')}</span>}
              {activeIsLocal && <span className="backend-badge local">LOCAL</span>}
              {activeIsSerial && <span className="backend-badge serial">SERIAL</span>}
              {activeProfile?.environmentTag && (
                <span className={`env-badge env-${activeProfile.environmentTag}`}>
                  <i aria-hidden="true" />
                  {ENVIRONMENT_TAG_META[activeProfile.environmentTag].shortLabel}
                </span>
              )}
              {(activeLogs?.plain || activeLogs?.cast) && (
                <span className="recording-pill" role="status">
                  <i aria-hidden="true" />
                  {activeLogs.cast && activeLogs.plain ? '日志+录制中' : activeLogs.cast ? '正在录制 .cast' : '正在记录日志'}
                </span>
              )}
            </span>
            <span className="workspace-state"><span className={`status-dot ${activeSession?.status === 'connected' ? 'online' : ''}`} />{activeSession ? statusLabel(activeSession, locale) : activeLeaf?.sessionRef ? t('waitingRestore') : t('waitingSession')}</span>
          </div>
        </div>
        <div className="workspace-actions">
          {activeTab ? (
            <>
              <DropdownMenu
                triggerIcon="layout"
                triggerLabel={t('layoutMenu')}
                showCaret
                ariaLabel={t('layoutMenu')}
                title={t('groupSectionLayout')}
                active={Boolean(zoomedPaneId || props.fullscreen)}
                align="right"
              >
                <div className="dropdown-layout-grid" role="group" aria-label={locale === 'en-US' ? 'Layout Templates' : '布局模板'}>
                  <button type="button" onClick={() => props.onApplyTemplate(1)} title={t('layoutSingle')}>{t('layoutSingle')}</button>
                  <button type="button" onClick={() => props.onApplyTemplate(2)} title={t('layoutDual')}>{t('layoutDual')}</button>
                  <button type="button" onClick={() => props.onApplyTemplate(4)} title={t('layoutQuad')}>{t('layoutQuad')}</button>
                </div>
                <MenuDivider />
                <MenuSection label={t('groupSectionLayout')}>
                  <MenuItem
                    icon="layout"
                    label={t('splitRight')}
                    shortcut={props.settings.shortcuts.splitHorizontal}
                    onClick={() => props.onSplit('horizontal')}
                  />
                  <MenuItem
                    icon="layout"
                    label={t('splitDown')}
                    shortcut={props.settings.shortcuts.splitVertical}
                    onClick={() => props.onSplit('vertical')}
                  />
                  <MenuItem
                    icon="sliders"
                    label={zoomedPaneId ? t('restorePane') : t('zoomPane')}
                    shortcut={props.settings.shortcuts.toggleZoomPane}
                    disabled={activeTabPaneCount < 2}
                    active={Boolean(zoomedPaneId)}
                    onClick={() => toggleZoomPane()}
                  />
                  {props.onToggleFullscreen && (
                    <MenuItem
                      icon="terminal"
                      label={props.fullscreen ? t('exitFullscreenMode') : t('fullscreenMode')}
                      shortcut={props.settings.shortcuts.toggleFullscreen}
                      active={Boolean(props.fullscreen)}
                      onClick={props.onToggleFullscreen}
                    />
                  )}
                </MenuSection>
              </DropdownMenu>

              <DropdownMenu
                triggerIcon="sliders"
                triggerLabel={t('sessionToolsMenu')}
                showCaret
                ariaLabel={t('sessionToolsMenu')}
                title={t('groupSectionRecording')}
                indicatorDot={Boolean(syncBroadcast || activeLogs?.plain || activeLogs?.cast)}
                active={Boolean(syncBroadcast || activeLogs?.plain || activeLogs?.cast)}
                align="right"
              >
                <MenuItem
                  icon="connection"
                  label={t('syncBroadcast')}
                  disabled={activeTabConnectedPaneIds.length < 2}
                  active={Boolean(syncBroadcast)}
                  onClick={toggleSyncBroadcast}
                />
                <MenuDivider />
                <MenuSection label={t('groupSectionRecording')}>
                  <MenuItem
                    icon="log"
                    label={activeLogs?.plain ? t('stopSessionLog') : `${t('sessionLog')} (.log)`}
                    disabled={!activeSessionId}
                    active={Boolean(activeLogs?.plain)}
                    onClick={() => void toggleSessionLogging('plain-text')}
                  />
                  <MenuItem
                    icon="log"
                    label={activeLogs?.cast ? t('stopRecordCast') : `${t('recordCast')} (.cast)`}
                    disabled={!activeSessionId}
                    active={Boolean(activeLogs?.cast)}
                    onClick={() => void toggleSessionLogging('asciinema-cast')}
                  />
                  <MenuItem
                    icon="download"
                    label={t('exportScrollback')}
                    disabled={!activeSessionId}
                    onClick={() => void exportActiveScrollback()}
                  />
                </MenuSection>
                {props.onOpenCastPlayer && (
                  <>
                    <MenuDivider />
                    <MenuItem
                      icon="terminal"
                      label={t('playbackCast')}
                      onClick={() => props.onOpenCastPlayer?.()}
                    />
                  </>
                )}
              </DropdownMenu>

              <button
                className={activeTab && !activeIsNonSsh && sftpPanes.has(activeTab.activePaneId) ? 'toolbar-button active' : 'toolbar-button'}
                type="button"
                disabled={!activeSessionId || activeIsNonSsh}
                onClick={toggleSftp}
                title={activeIsNonSsh ? (activeIsSerial ? 'SERIAL-UNSUPPORTED' : 'LOCAL-PTY-UNSUPPORTED') : `${t('filesPanel')} (${props.settings.shortcuts.toggleSftp})`}
              >
                <Icon name="folder" />
                <span className="toolbar-label">{t('filesPanel')}</span>
              </button>
              <button
                className={props.operationsOpen ? 'toolbar-button active' : 'toolbar-button'}
                type="button"
                onClick={props.onToggleOperations}
                title={`${t('operationsPanel')} (${props.settings.shortcuts.toggleOperations})`}
              >
                <Icon name="server" />
                <span className="toolbar-label">{t('operationsPanel')}</span>
              </button>
            </>
          ) : (
            props.onOpenCommandPalette && (
              <button
                className="toolbar-button"
                type="button"
                onClick={props.onOpenCommandPalette}
                title={`${t('commandPaletteShort')} (${props.settings.shortcuts.commandPalette})`}
              >
                <Icon name="command" />
                <span className="toolbar-label">{t('commandPaletteShort')}</span>
              </button>
            )
          )}

          {props.isDetachedWindow && props.onMergeToMain ? (
            <button className="primary-button" type="button" onClick={props.onMergeToMain}>{t('mergeToMain')}</button>
          ) : (
            <DropdownMenu
              triggerIcon="plus"
              triggerLabel={locale === 'en-US' ? 'New' : '新建'}
              showCaret
              triggerClassName="primary-button"
              ariaLabel={t('createMenu')}
              title={t('createMenu')}
              align="right"
            >
              <MenuItem icon="connection" label={t('newSshConnection')} onClick={props.onNewConnection} />
              <MenuItem
                icon="terminal"
                label={t('localTerminal')}
                hint={defaultLocal?.name}
                onClick={() => props.onStartLocalSession()}
              />
              {props.onOpenSerialModal && (
                <MenuItem icon="plug" label={t('serialConsole')} onClick={props.onOpenSerialModal} />
              )}
              {props.onOpenContainerModal && (
                <MenuItem icon="box" label={t('containerShell')} onClick={props.onOpenContainerModal} />
              )}
            </DropdownMenu>
          )}
        </div>
      </header>

      <div className="workspace-tabbar">
        <div className="session-tabs" role="tablist" aria-label={locale === 'en-US' ? 'Workspace Tabs' : '工作区标签'}>
          {props.tabs.map((tab) => {
            const leaves = leafNodes(tab.root)
            const sessionIds = leaves.map((leaf) => props.sessionsByPane[leaf.id]).filter(Boolean)
            const online = sessionIds.some((id) => props.sessions.find((session) => session.id === id)?.status === 'connected')
            const hasLocal = sessionIds.some((id) => props.sessions.find((session) => session.id === id)?.backend === 'localPty')
              || leaves.some((leaf) => leaf.sessionRef?.backendType === 'localPty')
            const hasSerial = sessionIds.some((id) => props.sessions.find((session) => session.id === id)?.backend === 'serial')
              || leaves.some((leaf) => leaf.sessionRef?.backendType === 'serial')
            const tabEnv = leaves
              .map((leaf) => props.assets?.connections.find((candidate) => candidate.id === leaf.sessionRef?.connectionId)?.environmentTag)
              .find(Boolean)
            const hasAlert = unreadAlertTabs.has(tab.id)
            return (
              <div key={tab.id} draggable={!props.isDetachedWindow} className={`${tab.id === activeTab?.id ? 'session-tab active' : 'session-tab'}${tabEnv ? ` env-border-${tabEnv}` : ''}`} role="tab" aria-selected={tab.id === activeTab?.id}
                onDragStart={() => setDraggedTabId(tab.id)} onDragOver={(event) => event.preventDefault()} onDrop={() => { if (draggedTabId) props.onReorderTab(draggedTabId, tab.id); setDraggedTabId(undefined) }}>
                <button className="tab-activate" type="button" onClick={() => props.onActivateTab(tab.id)}><span className={`status-dot ${online ? 'online' : ''}`} /><span>{tab.title}</span>{hasLocal && <span className="backend-badge local">LOCAL</span>}{hasSerial && <span className="backend-badge serial">SERIAL</span>}{tabEnv && <span className={`env-badge env-${tabEnv}`}><i aria-hidden="true" />{ENVIRONMENT_TAG_META[tabEnv].shortLabel}</span>}{hasAlert && <span className="tab-alert-dot" title="有新提醒" />}{leaves.length > 1 && <small>{leaves.length}</small>}</button>
                {!props.isDetachedWindow && props.onDetachTab && (
                  <button className="tab-detach" type="button" title={t('detachTab')} aria-label={t('detachTab')} onClick={(event) => { event.stopPropagation(); props.onDetachTab?.(tab.id) }}>↗</button>
                )}
                <button className="tab-close" type="button" aria-label={t('close')} onClick={(event) => { event.stopPropagation(); props.onCloseTab(tab.id) }}><Icon name="close" /></button>
              </div>
            )
          })}
        </div>
        {!props.isDetachedWindow && (
          <button className="recently-closed" type="button" disabled={props.recentlyClosedCount === 0} onClick={props.onRestoreRecentlyClosed} title={t('recentlyClosed')}>↶ {t('recentlyClosed')}{props.recentlyClosedCount > 0 ? ` ${props.recentlyClosedCount}` : ''}</button>
        )}
      </div>

      {syncBroadcast && activeTab && syncBroadcast.tabId === activeTab.id && (
        <div className="sync-broadcast-banner" role="region" aria-label="同步键入广播警示">
          <div>
            <strong>同步键入广播已开启</strong>
            <span>
              正在向当前标签内已勾选的 {syncBroadcast.paneIds.length} 个窗格同步发送键盘输入；按 Esc 一键退出。
              {syncBroadcast.blurReminder && '（窗口曾失焦，请确认后再继续键入）'}
            </span>
          </div>
          <div className="sync-broadcast-actions">
            {syncBroadcast.blurReminder && (
              <button
                type="button"
                onClick={() => setSyncBroadcast((curr) => (curr ? { ...curr, blurReminder: false } : undefined))}
              >
                继续广播
              </button>
            )}
            <button type="button" className="danger" onClick={() => setSyncBroadcast(undefined)}>
              退出广播 (Esc)
            </button>
          </div>
        </div>
      )}

      <div className="workspace-content">
        {(props.error || props.warning || boundaryNotice) && <div className={props.error ? 'inline-error' : 'inline-warning'} role={props.error ? 'alert' : 'status'}>{props.error ?? props.warning ?? boundaryNotice}</div>}
        {props.tabs.flatMap((tab) => leafNodes(tab.root).map((leaf) => {
          const sessionId = props.sessionsByPane[leaf.id]
          const session = props.sessions.find((candidate) => candidate.id === sessionId)
          if (!session || session.backend === 'localPty' || session.backend === 'serial') return null
          const visible = tab.id === activeTab?.id && leaf.id === tab.activePaneId && sftpPanes.has(leaf.id)
          return <Suspense fallback={null} key={`${leaf.id}:${session.id}`}><SftpPanel
            session={session}
            visible={visible}
            onClose={() => setSftpPanes((current) => { const next = new Set(current); next.delete(leaf.id); return next })}
            defaultDownloadDirectory={props.settings.defaultDownloadDirectory}
            defaultBandwidthLimitKbps={props.settings.transferBandwidthLimitKbps}
            transferMaxConcurrency={props.settings.transferMaxConcurrency}
            connectionId={leaf.sessionRef?.connectionId}
            terminalCwd={remoteCwdBySession[session.id]}
          /></Suspense>
        }))}
        {!activeTab ? (
          <EmptyWorkspace
            onNewConnection={props.onNewConnection}
            onStartLocalSession={props.onStartLocalSession}
            onOpenSerialModal={props.onOpenSerialModal}
            onOpenContainerModal={props.onOpenContainerModal}
            onOpenSshConfigImport={props.onOpenSshConfigImport}
            onOpenCommandPalette={props.onOpenCommandPalette}
          />
        ) : props.tabs.map((tab) => (
          <div className="workspace-tab-surface" hidden={tab.id !== activeTab.id} key={tab.id}>
            <PaneTree
              node={tab.root} tab={tab} {...props}
              activePaneId={tab.activePaneId}
              zoomedPaneId={zoomedPaneByTab[tab.id]}
              totalPaneCount={leafNodes(tab.root).length}
              draggedPaneId={draggedPaneId}
              dropTargetPaneId={dropTargetPaneId}
              onDragPaneStart={setDraggedPaneId}
              onDragPaneOver={setDropTargetPaneId}
              onDragPaneEnd={() => { setDraggedPaneId(undefined); setDropTargetPaneId(undefined) }}
              onDropPane={(targetPaneId) => {
                if (draggedPaneId && draggedPaneId !== targetPaneId) {
                  props.onSwapPanes?.(tab.id, draggedPaneId, targetPaneId)
                }
                setDraggedPaneId(undefined)
                setDropTargetPaneId(undefined)
              }}
              onToggleZoomPane={toggleZoomPane}
              syncBroadcast={syncBroadcast}
              logsBySession={logsBySession}
              onToggleBroadcastPane={togglePaneInBroadcast}
              onSyncInput={sendSyncInput}
              onExitSyncBroadcast={() => setSyncBroadcast(undefined)}
              onTerminalNotification={handleTerminalNotification}
              onRegisterScrollbackExporter={(sessionId, exporter) => {
                if (exporter) scrollbackExporters.current[sessionId] = exporter
                else delete scrollbackExporters.current[sessionId]
              }}
              onDimensionsChange={(sessionId, columns, rows) => {
                dimensionsBySession.current[sessionId] = { columns, rows }
              }}
              onRemoteCwdChange={(sessionId, path) => setRemoteCwdBySession((current) => (
                current[sessionId] === path ? current : { ...current, [sessionId]: path }
              ))}
            />
          </div>
        ))}
        {toasts.length > 0 && (
          <div className="workspace-toast-stack" role="region" aria-label="终端通知">
            {toasts.map((toast) => (
              <div className={`workspace-toast kind-${toast.kind}`} key={toast.id} role="status">
                <div>
                  <strong>{toast.title}</strong>
                  <span>{toast.body}</span>
                </div>
                <div className="workspace-toast-actions">
                  {toast.action && toast.actionLabel && (
                    <button
                      type="button"
                      onClick={() => {
                        toast.action?.()
                        setToasts((curr) => curr.filter((t) => t.id !== toast.id))
                      }}
                    >
                      {toast.actionLabel}
                    </button>
                  )}
                  <button
                    type="button"
                    aria-label="关闭通知"
                    onClick={() => setToasts((curr) => curr.filter((t) => t.id !== toast.id))}
                  >
                    ×
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
      <footer className="workspace-footer"><span><Icon name="shield" />{t('layoutSecurityFootnote')}</span><span>{activeTab ? `${leafNodes(activeTab.root).length}/10 panes` : 'IPC v1'}</span></footer>
      {props.operationsOpen && (
        <Suspense fallback={null}>
          <OperationsPanel
            sessions={props.sessions}
            activeSessionId={activeSessionId}
            activeConnectionId={activeLeaf?.sessionRef?.connectionId}
            assets={props.assets}
            onQuickCommandsChanged={props.onQuickCommandsChanged}
            onClose={props.onCloseOperations}
          />
        </Suspense>
      )}
    </section>
  )
}

interface PaneTreeProps extends WorkspaceViewProps {
  node: PaneNode
  tab: WorkspaceTab
  activePaneId: string
  zoomedPaneId?: string
  totalPaneCount: number
  draggedPaneId?: string
  dropTargetPaneId?: string
  onDragPaneStart: (paneId: string) => void
  onDragPaneOver: (paneId: string) => void
  onDragPaneEnd: () => void
  onDropPane: (targetPaneId: string) => void
  onToggleZoomPane: (paneId?: string) => void
  syncBroadcast?: SyncBroadcastState
  logsBySession: Map<string, { plain?: SessionLogStatus; cast?: SessionLogStatus }>
  onToggleBroadcastPane: (paneId: string) => void
  onSyncInput: (data: string) => void
  onExitSyncBroadcast: () => void
  onTerminalNotification: (notice: { sessionId: string; kind: 'bell' | 'task-done'; durationSeconds?: number }) => void
  onRegisterScrollbackExporter: (sessionId: string, exporter?: () => string) => void
  onDimensionsChange: (sessionId: string, columns: number, rows: number) => void
  onRemoteCwdChange: (sessionId: string, path: string) => void
}

function PaneTree(props: PaneTreeProps) {
  const { node } = props
  const { t } = useI18n()
  if (node.type === 'leaf') {
    const sessionId = props.sessionsByPane[node.id]
    const session = props.sessions.find((candidate) => candidate.id === sessionId)
    const profile = node.sessionRef?.connectionId ? props.assets?.connections.find((candidate) => candidate.id === node.sessionRef?.connectionId) : undefined
    const localProfile = node.sessionRef?.localProfileId
      ? props.localProfiles?.profiles.find((candidate) => candidate.id === node.sessionRef?.localProfileId)
      : undefined
    const detectedLocal = node.sessionRef?.localProfileId
      ? props.detectedLocalShells.find((candidate) => candidate.id === node.sessionRef?.localProfileId)
      : undefined
    const isLocal = session?.backend === 'localPty' || node.sessionRef?.backendType === 'localPty'
    const isSerial = session?.backend === 'serial' || node.sessionRef?.backendType === 'serial'
    const active = node.id === props.activePaneId && props.tab.id === props.activeTabId
    const broadcastInTab = props.syncBroadcast?.tabId === props.tab.id
    const paneInBroadcast = Boolean(broadcastInTab && props.syncBroadcast?.paneIds.includes(node.id))
    const paneLogs = sessionId ? props.logsBySession.get(sessionId) : undefined
    const activeLoggingLabel = paneLogs?.cast && paneLogs?.plain
      ? 'LOG + REC'
      : paneLogs?.cast
        ? 'REC .cast'
        : paneLogs?.plain
          ? 'LOG'
          : undefined
    const isZoomed = props.zoomedPaneId === node.id
    const isDropTarget = props.dropTargetPaneId === node.id && props.draggedPaneId !== node.id

    return (
      <section
        className={`${active ? 'workspace-pane active' : 'workspace-pane'}${profile?.environmentTag ? ` env-border-${profile.environmentTag}` : ''}${paneInBroadcast ? ' sync-broadcast-pane' : ''}${isZoomed ? ' pane-zoomed' : ''}${isDropTarget ? ' pane-drop-target' : ''}`}
        onPointerDown={() => props.onActivatePane(props.tab.id, node.id)}
        onDragOver={(event) => {
          if (!props.draggedPaneId || props.draggedPaneId === node.id) return
          event.preventDefault()
          props.onDragPaneOver(node.id)
        }}
        onDrop={(event) => {
          if (!props.draggedPaneId) return
          event.preventDefault()
          props.onDropPane(node.id)
        }}
        aria-label={`终端窗格 ${node.id}`}
      >
        <header
          className="pane-header"
          draggable={props.totalPaneCount > 1}
          title={props.totalPaneCount > 1 ? t('paneDragHint') : undefined}
          onDragStart={(event) => {
            event.dataTransfer.effectAllowed = 'move'
            props.onDragPaneStart(node.id)
          }}
          onDragEnd={() => props.onDragPaneEnd()}
        >
          <span>
            <span className={`status-dot ${session?.status === 'connected' ? 'online' : ''}`} />
            {session?.title ?? node.sessionRef?.title ?? profile?.name ?? localProfile?.name ?? detectedLocal?.name ?? '空窗格'}
            {isLocal && <span className="backend-badge local">LOCAL</span>}
            {isSerial && <span className="backend-badge serial">SERIAL</span>}
            {profile?.environmentTag && <span className={`env-badge env-${profile.environmentTag}`}><i aria-hidden="true" />{ENVIRONMENT_TAG_META[profile.environmentTag].shortLabel}</span>}
          </span>
          <div>
            {broadcastInTab && session?.status === 'connected' && (
              <label className="pane-sync-toggle" title="勾选以接收当前标签同步广播键盘输入">
                <input
                  type="checkbox"
                  checked={paneInBroadcast}
                  onChange={() => props.onToggleBroadcastPane(node.id)}
                />
                同步
              </label>
            )}
            {props.totalPaneCount > 1 && (
              <button
                type="button"
                className={isZoomed ? 'active' : undefined}
                title={`${isZoomed ? t('restorePane') : t('zoomPane')} (${props.settings.shortcuts.toggleZoomPane})`}
                onClick={(event) => { event.stopPropagation(); props.onToggleZoomPane(node.id) }}
              >
                {isZoomed ? '▣' : '⛶'}
              </button>
            )}
            {node.sessionRef && <button type="button" title={isLocal ? '使用同一本地终端新建标签' : '使用同一连接新建标签'} onClick={() => props.onDuplicateConnection(node.sessionRef!)}>＋标签</button>}
            <button type="button" title={`关闭窗格 (${props.settings.shortcuts.closePane})`} onClick={() => props.onClosePane(props.tab.id, node.id)}><Icon name="close" /></button>
          </div>
        </header>
        <div className="pane-content">
          {session ? <>
            <Suspense fallback={<div className="pane-placeholder" role="status"><p>正在初始化终端…</p></div>}>
              <TerminalView
                session={session}
                active={active}
                settings={props.settings}
                onReconnect={() => props.onReconnectSession(session.id)}
                onCancelAutoReconnect={() => props.onCancelAutoReconnect(session.id)}
                onRemoteCwdChange={(path) => props.onRemoteCwdChange(session.id, path)}
                syncBroadcastActive={paneInBroadcast}
                syncBroadcastCount={props.syncBroadcast?.paneIds.length ?? 0}
                onSyncInput={props.onSyncInput}
                onExitSyncBroadcast={props.onExitSyncBroadcast}
                activeLoggingLabel={activeLoggingLabel}
                onTerminalNotification={props.onTerminalNotification}
                onRegisterScrollbackExporter={props.onRegisterScrollbackExporter}
                onDimensionsChange={props.onDimensionsChange}
              />
            </Suspense>
          </> : (
            <div className="pane-placeholder">
              <span className="pane-placeholder-icon"><Icon name={node.sessionRef && !isLocal ? 'connection' : 'terminal'} /></span>
              {node.sessionRef?.backendType === 'localPty' ? (
                localProfile || detectedLocal ? <>
                  <strong>{localProfile?.name ?? detectedLocal?.name ?? node.sessionRef.title}</strong>
                  <p>已恢复本地终端入口，点击即可启动新的 ConPTY 会话。</p>
                  <button type="button" onClick={() => props.onRestorePane(props.tab.id, node.id, node.sessionRef!)}>启动本地终端</button>
                </> : <>
                  <strong>本地终端配置已不存在</strong>
                  <p>配置 ID {node.sessionRef.localProfileId} 无法解析，可启动默认本地 Shell 或关闭窗格。</p>
                  <span className="error-code">LOCAL-PTY-PROFILE-NOT-FOUND</span>
                  <div className="pane-placeholder-actions">
                    <button type="button" onClick={() => props.onStartLocalSession()}>启动默认本地终端</button>
                  </div>
                </>
              ) : node.sessionRef && !profile ? <><strong>保存的连接已不存在</strong><p>连接 ID {node.sessionRef.connectionId} 无法解析，可关闭窗格或选择新的连接替换。</p><span className="error-code">WORKSPACE-CONNECTION-MISSING</span></> : node.sessionRef ? <><strong>{profile?.name ?? node.sessionRef.title}</strong><p>已恢复布局入口。连接前会重新验证主机密钥和认证。</p><button type="button" onClick={() => props.onRestorePane(props.tab.id, node.id, node.sessionRef!)}>恢复连接</button></> : <>
                <strong>选择此窗格的会话类型</strong>
                <p>可在同标签内混排本地 Shell 与远程 SSH 会话。</p>
                <div className="pane-placeholder-actions">
                  <button type="button" onClick={() => props.onStartLocalSession()}>启动本地终端</button>
                  <button type="button" className="secondary" onClick={props.onNewConnection}>连接 SSH 服务器</button>
                </div>
                {props.detectedLocalShells.length > 0 && (
                  <div className="pane-shell-chips">
                    {props.detectedLocalShells.slice(0, 4).map((shell) => (
                      <button key={shell.id} type="button" onClick={() => props.onStartLocalSession(shell.id, shell.name)}>
                        {shell.name}
                      </button>
                    ))}
                  </div>
                )}
              </>}
            </div>
          )}
        </div>
      </section>
    )
  }

  const zoomId = props.zoomedPaneId
  const leftHasZoom = Boolean(zoomId && leafNodes(node.children[0]).some((leaf) => leaf.id === zoomId))
  const rightHasZoom = Boolean(zoomId && leafNodes(node.children[1]).some((leaf) => leaf.id === zoomId))

  return (
    <div className={`pane-split ${node.direction}`}>
      <div
        className={`split-child${zoomId && !leftHasZoom ? ' pane-zoomed-hidden' : ''}${leftHasZoom ? ' pane-zoomed-branch' : ''}`}
        style={leftHasZoom ? { flexBasis: '100%' } : { flexBasis: `${node.ratio * 100}%` }}
      >
        <PaneTree {...props} node={node.children[0]} />
      </div>
      {!zoomId && (
        <button className="pane-divider" type="button" aria-label="调整窗格大小" onPointerDown={(event) => beginResize(event, node.direction, (ratio) => props.onResizeSplit(props.tab.id, node.id, ratio))} />
      )}
      <div
        className={`split-child${zoomId && !rightHasZoom ? ' pane-zoomed-hidden' : ''}${rightHasZoom ? ' pane-zoomed-branch' : ''}`}
        style={rightHasZoom ? { flexBasis: '100%' } : { flexBasis: `${(1 - node.ratio) * 100}%` }}
      >
        <PaneTree {...props} node={node.children[1]} />
      </div>
    </div>
  )
}

function beginResize(event: ReactPointerEvent<HTMLButtonElement>, direction: 'horizontal' | 'vertical', onResize: (ratio: number) => void) {
  event.preventDefault(); event.stopPropagation()
  const container = event.currentTarget.parentElement
  if (!container) return
  const move = (pointer: PointerEvent) => {
    const rect = container.getBoundingClientRect()
    onResize(direction === 'horizontal' ? (pointer.clientX - rect.left) / rect.width : (pointer.clientY - rect.top) / rect.height)
  }
  const stop = () => { window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', stop) }
  window.addEventListener('pointermove', move); window.addEventListener('pointerup', stop)
}

function EmptyWorkspace({
  onNewConnection,
  onStartLocalSession,
  onOpenSerialModal,
  onOpenContainerModal,
  onOpenSshConfigImport,
  onOpenCommandPalette,
}: {
  onNewConnection: () => void
  onStartLocalSession: (profileId?: string, title?: string) => void
  onOpenSerialModal?: () => void
  onOpenContainerModal?: () => void
  onOpenSshConfigImport?: () => void
  onOpenCommandPalette?: () => void
}) {
  const { t } = useI18n()
  return <div className="empty-workspace">
    <div className="terminal-orbit" aria-hidden="true"><span className="orbit orbit-one" /><span className="orbit orbit-two" /><span className="terminal-core"><Icon name="terminal" /></span></div>
    <span className="eyebrow">UNIFIED CONSOLE</span>
    <h2>{t('emptyWorkspaceTitle')}</h2>
    <p>{t('emptyWorkspaceDesc')}</p>
    <div className="empty-workspace-actions">
      <button className="primary-button large" type="button" onClick={() => onStartLocalSession()}><Icon name="terminal" />{t('openLocalTerminal')}</button>
      <button className="secondary-button large" type="button" onClick={onNewConnection}><Icon name="connection" />{t('newSshConnection')}</button>
    </div>
    {(onOpenSerialModal || onOpenContainerModal || onOpenSshConfigImport || onOpenCommandPalette) && (
      <div className="empty-secondary-links">
        {onOpenSerialModal && (
          <button type="button" onClick={onOpenSerialModal}><Icon name="plug" />{t('serialConsole')}</button>
        )}
        {onOpenContainerModal && (
          <button type="button" onClick={onOpenContainerModal}><Icon name="box" />{t('containerShell')}</button>
        )}
        {onOpenSshConfigImport && (
          <button type="button" onClick={onOpenSshConfigImport}><Icon name="download" />{t('importSshConfigShort')}</button>
        )}
        {onOpenCommandPalette && (
          <button type="button" onClick={onOpenCommandPalette}><Icon name="command" />{t('commandPaletteShort')}</button>
        )}
      </div>
    )}
    <span className="empty-footnote">{t('emptyWorkspaceFootnote')}</span>
  </div>
}

function statusLabel(session: ManagedSession, locale: 'zh-CN' | 'en-US'): string {
  if (session.reconnecting) {
    return session.backend === 'localPty'
      ? (locale === 'en-US' ? 'Restarting' : '正在重启')
      : (locale === 'en-US' ? 'Reconnecting' : '正在重新连接')
  }
  if (session.status === 'connected') {
    if (session.backend === 'localPty') return t('localTerminalReady', locale)
    if (session.backend === 'serial') return t('serialReady', locale)
    return t('terminalReady', locale)
  }
  if (session.status === 'disconnected') {
    if (session.backend === 'localPty') return t('processExited', locale)
    if (session.backend === 'serial') return t('disconnected', locale)
    return t('connectionDisconnected', locale)
  }
  if (session.status === 'failed') return t('failed', locale)
  return t('connecting', locale)
}
