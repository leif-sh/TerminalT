import type { SessionState } from '../../domain/session/types'
import { leafNodes, type WorkspaceTab } from '../../domain/workspace/types'

export interface SyncBroadcastState {
  tabId: string
  paneIds: string[]
  blurReminder: boolean
}

export function newlyAttachedSftpPanes(
  previous: Record<string, string>,
  next: Record<string, string>,
  sessions: readonly Pick<SessionState, 'id' | 'backend'>[] = [],
): string[] {
  const localIds = new Set(sessions.filter((session) => session.backend === 'localPty').map((session) => session.id))
  return Object.entries(next)
    .filter(([paneId, sessionId]) => previous[paneId] !== sessionId && !localIds.has(sessionId))
    .map(([paneId]) => paneId)
}

export function connectedPaneIdsForTab(
  tab: WorkspaceTab | undefined,
  sessionsByPane: Record<string, string>,
  sessions: readonly Pick<SessionState, 'id' | 'status'>[],
): string[] {
  if (!tab) return []
  const connectedIds = new Set(
    sessions.filter((session) => session.status === 'connected').map((session) => session.id),
  )
  return leafNodes(tab.root)
    .map((leaf) => leaf.id)
    .filter((paneId) => {
      const sid = sessionsByPane[paneId]
      return Boolean(sid && connectedIds.has(sid))
    })
}

export function reconcileSyncBroadcast(
  state: SyncBroadcastState | undefined,
  activeTab: WorkspaceTab | undefined,
  sessionsByPane: Record<string, string>,
  sessions: readonly Pick<SessionState, 'id' | 'status'>[],
): SyncBroadcastState | undefined {
  if (!state || !activeTab || state.tabId !== activeTab.id) {
    return undefined
  }
  const available = new Set(connectedPaneIdsForTab(activeTab, sessionsByPane, sessions))
  if (available.size < 2) {
    return undefined
  }
  const pruned = state.paneIds.filter((paneId) => available.has(paneId))
  if (pruned.length < 2) {
    return undefined
  }
  if (pruned.length === state.paneIds.length) {
    return state
  }
  return { ...state, paneIds: pruned }
}
