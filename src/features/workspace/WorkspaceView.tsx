import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react'
import { Icon } from '../../components/Icon'
import { ENVIRONMENT_TAG_META, type ConnectionAssetSnapshot } from '../../domain/connection/types'
import { leafNodes, type PaneNode, type RestorableSessionRef, type WorkspaceTab } from '../../domain/workspace/types'
import type { TerminalSettings } from '../../domain/terminal/settings'
import type { ManagedSession } from '../sessions/useSessionController'
import { SftpPanel } from '../sftp/SftpPanel'
import { TerminalView } from '../terminal/TerminalView'
import { OperationsPanel } from '../operations/OperationsPanel'
import { newlyAttachedSftpPanes } from './viewState'

interface WorkspaceViewProps {
  tabs: WorkspaceTab[]
  activeTabId?: string
  sessionsByPane: Record<string, string>
  sessions: ManagedSession[]
  assets?: ConnectionAssetSnapshot
  recentlyClosedCount: number
  settings: TerminalSettings
  error?: string
  warning?: string
  onNewConnection: () => void
  onActivateTab: (tabId: string) => void
  onActivatePane: (tabId: string, paneId: string) => void
  onSplit: (direction: 'horizontal' | 'vertical') => void
  onClosePane: (tabId: string, paneId: string) => void
  onCloseTab: (tabId: string) => void
  onResizeSplit: (tabId: string, splitId: string, ratio: number) => void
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
}

export function WorkspaceView(props: WorkspaceViewProps) {
  const [sftpPanes, setSftpPanes] = useState<Set<string>>(() => new Set())
  const seenSessionsByPane = useRef<Record<string, string>>({})
  const [draggedTabId, setDraggedTabId] = useState<string>()
  const lastSftpSignal = useRef(props.sftpToggleSignal ?? 0)
  const activeTab = props.tabs.find((tab) => tab.id === props.activeTabId) ?? props.tabs[0]
  const activeSessionId = activeTab ? props.sessionsByPane[activeTab.activePaneId] : undefined
  const activeSession = props.sessions.find((session) => session.id === activeSessionId)
  const activeLeaf = activeTab ? leafNodes(activeTab.root).find((leaf) => leaf.id === activeTab.activePaneId) : undefined
  const activeProfile = activeLeaf?.sessionRef
    ? props.assets?.connections.find((candidate) => candidate.id === activeLeaf.sessionRef?.connectionId)
    : undefined

  useEffect(() => {
    const newlyAttached = newlyAttachedSftpPanes(seenSessionsByPane.current, props.sessionsByPane)
    seenSessionsByPane.current = { ...props.sessionsByPane }
    if (newlyAttached.length > 0) {
      setSftpPanes((current) => new Set([...current, ...newlyAttached]))
    }
  }, [props.sessionsByPane])

  useEffect(() => {
    const signal = props.sftpToggleSignal ?? 0
    if (signal === lastSftpSignal.current) return
    lastSftpSignal.current = signal
    if (!activeSessionId || !activeTab) return
    setSftpPanes((current) => {
      const next = new Set(current)
      if (next.has(activeTab.activePaneId)) next.delete(activeTab.activePaneId); else next.add(activeTab.activePaneId)
      return next
    })
  }, [props.sftpToggleSignal, activeSessionId, activeTab])

  const toggleSftp = () => {
    if (!activeSessionId || !activeTab) return
    setSftpPanes((current) => {
      const next = new Set(current)
      if (next.has(activeTab.activePaneId)) next.delete(activeTab.activePaneId); else next.add(activeTab.activePaneId)
      return next
    })
  }

  return (
    <section className="workspace" aria-label="终端工作区">
      <header className="workspace-toolbar">
        <div className="workspace-heading">
          <button className="workspace-menu-button" type="button" aria-label="打开应用菜单" title="打开应用菜单" onClick={props.onOpenNavigation}><Icon name="menu" /></button>
          <div>
            <span className="workspace-context">
              {activeSession?.title ?? activeTab?.title ?? '终端工作区'}
              {activeProfile?.environmentTag && (
                <span className={`env-badge env-${activeProfile.environmentTag}`}>
                  <i aria-hidden="true" />
                  {ENVIRONMENT_TAG_META[activeProfile.environmentTag].shortLabel}
                </span>
              )}
            </span>
            <span className="workspace-state"><span className={`status-dot ${activeSession?.status === 'connected' ? 'online' : ''}`} />{activeSession ? statusLabel(activeSession) : activeLeaf?.sessionRef ? '等待恢复连接' : '等待会话'}</span>
          </div>
        </div>
        <div className="workspace-actions">
          <div className="layout-template" aria-label="布局模板">
            <button type="button" onClick={() => props.onApplyTemplate(1)} title="单窗格">1</button>
            <button type="button" onClick={() => props.onApplyTemplate(2)} title="双窗格">2</button>
            <button type="button" onClick={() => props.onApplyTemplate(4)} title="四窗格">4</button>
          </div>
          <button className="toolbar-button" type="button" disabled={!activeTab} onClick={() => props.onSplit('horizontal')} title={`向右拆分 (${props.settings.shortcuts.splitHorizontal})`}><span className="split-glyph">▥</span>向右拆分</button>
          <button className="toolbar-button" type="button" disabled={!activeTab} onClick={() => props.onSplit('vertical')} title={`向下拆分 (${props.settings.shortcuts.splitVertical})`}><span className="split-glyph">▤</span>向下拆分</button>
          <button className={activeTab && sftpPanes.has(activeTab.activePaneId) ? 'toolbar-button active' : 'toolbar-button'} type="button" disabled={!activeSessionId} onClick={toggleSftp} title={`切换文件面板 (${props.settings.shortcuts.toggleSftp})`}><Icon name="folder" />文件</button>
          <button className={props.operationsOpen ? 'toolbar-button active' : 'toolbar-button'} type="button" onClick={props.onToggleOperations} title={`切换运维面板 (${props.settings.shortcuts.toggleOperations})`}><Icon name="server" />运维</button>
          <button className="primary-button" type="button" onClick={props.onNewConnection}><Icon name="plus" />新建连接</button>
        </div>
      </header>

      <div className="workspace-tabbar">
        <div className="session-tabs" role="tablist" aria-label="工作区标签">
          {props.tabs.map((tab) => {
            const leaves = leafNodes(tab.root)
            const sessionIds = leaves.map((leaf) => props.sessionsByPane[leaf.id]).filter(Boolean)
            const online = sessionIds.some((id) => props.sessions.find((session) => session.id === id)?.status === 'connected')
            const tabEnv = leaves
              .map((leaf) => props.assets?.connections.find((candidate) => candidate.id === leaf.sessionRef?.connectionId)?.environmentTag)
              .find(Boolean)
            return (
              <div key={tab.id} draggable className={`${tab.id === activeTab?.id ? 'session-tab active' : 'session-tab'}${tabEnv ? ` env-border-${tabEnv}` : ''}`} role="tab" aria-selected={tab.id === activeTab?.id}
                onDragStart={() => setDraggedTabId(tab.id)} onDragOver={(event) => event.preventDefault()} onDrop={() => { if (draggedTabId) props.onReorderTab(draggedTabId, tab.id); setDraggedTabId(undefined) }}>
                <button className="tab-activate" type="button" onClick={() => props.onActivateTab(tab.id)}><span className={`status-dot ${online ? 'online' : ''}`} /><span>{tab.title}</span>{tabEnv && <span className={`env-badge env-${tabEnv}`}><i aria-hidden="true" />{ENVIRONMENT_TAG_META[tabEnv].shortLabel}</span>}{leaves.length > 1 && <small>{leaves.length}</small>}</button>
                <button className="tab-close" type="button" aria-label="关闭标签" onClick={(event) => { event.stopPropagation(); props.onCloseTab(tab.id) }}><Icon name="close" /></button>
              </div>
            )
          })}
        </div>
        <button className="recently-closed" type="button" disabled={props.recentlyClosedCount === 0} onClick={props.onRestoreRecentlyClosed} title="恢复最近关闭的工作区">↶ 最近关闭{props.recentlyClosedCount > 0 ? ` ${props.recentlyClosedCount}` : ''}</button>
      </div>

      <div className="workspace-content">
        {(props.error || props.warning) && <div className={props.error ? 'inline-error' : 'inline-warning'} role={props.error ? 'alert' : 'status'}>{props.error ?? props.warning}</div>}
        {props.tabs.flatMap((tab) => leafNodes(tab.root).map((leaf) => {
          const sessionId = props.sessionsByPane[leaf.id]
          const session = props.sessions.find((candidate) => candidate.id === sessionId)
          if (!session) return null
          const visible = tab.id === activeTab?.id && leaf.id === tab.activePaneId && sftpPanes.has(leaf.id)
          return <SftpPanel key={`${leaf.id}:${session.id}`} session={session} visible={visible} onClose={() => setSftpPanes((current) => { const next = new Set(current); next.delete(leaf.id); return next })} defaultDownloadDirectory={props.settings.defaultDownloadDirectory} />
        }))}
        {!activeTab ? <EmptyWorkspace onNewConnection={props.onNewConnection} /> : props.tabs.map((tab) => (
          <div className="workspace-tab-surface" hidden={tab.id !== activeTab.id} key={tab.id}>
            <PaneTree
              node={tab.root} tab={tab} {...props}
              activePaneId={tab.activePaneId}
            />
          </div>
        ))}
      </div>
      <footer className="workspace-footer"><span><Icon name="shield" />布局仅保存连接入口，不保存终端内容或秘密</span><span>{activeTab ? `${leafNodes(activeTab.root).length}/10 窗格` : 'IPC v1'}</span></footer>
      {props.operationsOpen && <OperationsPanel sessions={props.sessions} activeSessionId={activeSessionId} onClose={props.onCloseOperations} />}
    </section>
  )
}

interface PaneTreeProps extends WorkspaceViewProps {
  node: PaneNode
  tab: WorkspaceTab
  activePaneId: string
}

function PaneTree(props: PaneTreeProps) {
  const { node } = props
  if (node.type === 'leaf') {
    const sessionId = props.sessionsByPane[node.id]
    const session = props.sessions.find((candidate) => candidate.id === sessionId)
    const profile = node.sessionRef ? props.assets?.connections.find((candidate) => candidate.id === node.sessionRef?.connectionId) : undefined
    const active = node.id === props.activePaneId && props.tab.id === props.activeTabId
    return (
      <section className={`${active ? 'workspace-pane active' : 'workspace-pane'}${profile?.environmentTag ? ` env-border-${profile.environmentTag}` : ''}`} onPointerDown={() => props.onActivatePane(props.tab.id, node.id)} aria-label={`终端窗格 ${node.id}`}>
        <header className="pane-header">
          <span><span className={`status-dot ${session?.status === 'connected' ? 'online' : ''}`} />{session?.title ?? node.sessionRef?.title ?? profile?.name ?? '空窗格'}{profile?.environmentTag && <span className={`env-badge env-${profile.environmentTag}`}><i aria-hidden="true" />{ENVIRONMENT_TAG_META[profile.environmentTag].shortLabel}</span>}</span>
          <div>
            {node.sessionRef && <button type="button" title="使用同一连接新建标签" onClick={() => props.onDuplicateConnection(node.sessionRef!)}>＋标签</button>}
            <button type="button" title={`关闭窗格 (${props.settings.shortcuts.closePane})`} onClick={() => props.onClosePane(props.tab.id, node.id)}><Icon name="close" /></button>
          </div>
        </header>
        <div className="pane-content">
          {session ? <>
            <TerminalView session={session} active={active} settings={props.settings} onReconnect={() => props.onReconnectSession(session.id)} onCancelAutoReconnect={() => props.onCancelAutoReconnect(session.id)} />
          </> : (
            <div className="pane-placeholder">
              <span className="pane-placeholder-icon"><Icon name={node.sessionRef ? 'connection' : 'terminal'} /></span>
              {node.sessionRef && !profile ? <><strong>保存的连接已不存在</strong><p>连接 ID {node.sessionRef.connectionId} 无法解析，可关闭窗格或选择新的连接替换。</p><span className="error-code">WORKSPACE-CONNECTION-MISSING</span></> : node.sessionRef ? <><strong>{profile?.name ?? node.sessionRef.title}</strong><p>已恢复布局入口。连接前会重新验证主机密钥和认证。</p><button type="button" onClick={() => props.onRestorePane(props.tab.id, node.id, node.sessionRef!)}>恢复连接</button></> : <><strong>选择此窗格的连接</strong><p>可新建服务器连接，或从左侧选择已保存连接。</p><button type="button" onClick={props.onNewConnection}>连接服务器</button></>}
            </div>
          )}
        </div>
      </section>
    )
  }

  return (
    <div className={`pane-split ${node.direction}`}>
      <div className="split-child" style={{ flexBasis: `${node.ratio * 100}%` }}><PaneTree {...props} node={node.children[0]} /></div>
      <button className="pane-divider" type="button" aria-label="调整窗格大小" onPointerDown={(event) => beginResize(event, node.direction, (ratio) => props.onResizeSplit(props.tab.id, node.id, ratio))} />
      <div className="split-child" style={{ flexBasis: `${(1 - node.ratio) * 100}%` }}><PaneTree {...props} node={node.children[1]} /></div>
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

function EmptyWorkspace({ onNewConnection }: { onNewConnection: () => void }) {
  return <div className="empty-workspace"><div className="terminal-orbit" aria-hidden="true"><span className="orbit orbit-one" /><span className="orbit orbit-two" /><span className="terminal-core"><Icon name="terminal" /></span></div><span className="eyebrow">TERMINAL WORKSPACE</span><h2>建立你的终端工作区</h2><p>连接服务器后，可用横向与纵向分屏同时观察多个独立会话。</p><button className="primary-button large" type="button" onClick={onNewConnection}><Icon name="terminal" />新建连接</button><span className="empty-footnote">恢复布局不会恢复远端进程、终端缓冲或未发送输入。</span></div>
}

function statusLabel(session: ManagedSession): string {
  if (session.reconnecting) return '正在重新连接'
  if (session.status === 'connected') return '终端就绪'
  if (session.status === 'disconnected') return '连接已断开'
  if (session.status === 'failed') return '连接失败'
  return '正在连接'
}
