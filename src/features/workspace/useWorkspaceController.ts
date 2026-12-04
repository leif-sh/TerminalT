import { useCallback, useEffect, useRef, useState } from 'react'
import type { ManagedSession } from '../sessions/useSessionController'
import {
  MAX_RECENTLY_CLOSED_TABS, closePane as closePaneInTree, countPanes, createEmptyTab,
  emptyWorkspace, findLeaf, leafNodes, persistedWorkspace, resizeSplit as resizeSplitInTree,
  sanitizeWorkspace, splitPane as splitPaneInTree, swapPanes as swapPanesInTree, updateLeaf,
  type RestorableSessionRef, type SplitDirection, type WorkspaceRuntime, type WorkspaceSnapshot, type WorkspaceTab,
} from '../../domain/workspace/types'
import { loadWorkspace, normalizeCommandError, saveWorkspace } from '../../lib/ipc'

const emptyRuntime: WorkspaceRuntime = { sessionsByPane: {} }

export function useWorkspaceController(options?: { detachedMode?: boolean }) {
  const detachedMode = options?.detachedMode === true
  const [snapshot, setSnapshotState] = useState<WorkspaceSnapshot>(emptyWorkspace)
  const [runtime, setRuntime] = useState<WorkspaceRuntime>(emptyRuntime)
  const [loaded, setLoaded] = useState(detachedMode)
  const [warning, setWarning] = useState<string>()
  const [error, setError] = useState<string>()
  const snapshotRef = useRef(snapshot)

  const setSnapshot = useCallback((update: WorkspaceSnapshot | ((current: WorkspaceSnapshot) => WorkspaceSnapshot)) => {
    setSnapshotState((current) => {
      const next = typeof update === 'function' ? update(current) : update
      snapshotRef.current = next
      return next
    })
  }, [])

  useEffect(() => {
    if (detachedMode) return
    let disposed = false
    void loadWorkspace().then((result) => {
      if (disposed) return
      const restored = sanitizeWorkspace(result.snapshot)
      snapshotRef.current = restored
      setSnapshotState(restored)
      setWarning(result.warningCode === 'WORKSPACE-SCHEMA-INVALID' ? '工作区文件损坏，已保留诊断副本并使用空白布局' : undefined)
      setLoaded(true)
    }).catch((cause) => {
      if (!disposed) { setError(normalizeCommandError(cause).message); setLoaded(true) }
    })
    return () => { disposed = true }
  }, [detachedMode])

  useEffect(() => {
    if (!loaded || detachedMode) return
    const timer = window.setTimeout(() => {
      void saveWorkspace(persistedWorkspace(snapshot)).then(() => setError(undefined)).catch((cause) => setError(normalizeCommandError(cause).message))
    }, 300)
    return () => window.clearTimeout(timer)
  }, [detachedMode, loaded, snapshot])

  const activeTab = snapshot.tabs.find((tab) => tab.id === snapshot.activeTabId) ?? snapshot.tabs[0]

  const activateTab = useCallback((tabId: string) => {
    setSnapshot((current) => current.tabs.some((tab) => tab.id === tabId) ? { ...current, activeTabId: tabId } : current)
  }, [setSnapshot])

  const activatePane = useCallback((tabId: string, paneId: string) => {
    setSnapshot((current) => ({
      ...current,
      activeTabId: tabId,
      tabs: current.tabs.map((tab) => tab.id === tabId && findLeaf(tab.root, paneId) ? { ...tab, activePaneId: paneId } : tab),
    }))
  }, [setSnapshot])

  const attachSession = useCallback((session: ManagedSession, reference?: RestorableSessionRef): string => {
    const current = snapshotRef.current
    const selected = current.tabs.find((tab) => tab.id === current.activeTabId)
    const canUseActive = selected && !runtime.sessionsByPane[selected.activePaneId]
    const tab = canUseActive ? selected : createEmptyTab(reference?.title ?? session.title)
    const paneId = tab.activePaneId
    setSnapshot((value) => {
      const tabs = canUseActive ? value.tabs : [...value.tabs, tab]
      return {
        ...value,
        activeTabId: tab.id,
        tabs: tabs.map((candidate) => candidate.id === tab.id ? {
          ...candidate,
          title: candidate.title === '新工作区' ? session.title : candidate.title,
          root: updateLeaf(candidate.root, paneId, (leaf) => ({ ...leaf, ...(reference ? { sessionRef: reference } : {}) })),
          activePaneId: paneId,
        } : candidate),
      }
    })
    setRuntime((value) => ({ ...value, sessionsByPane: { ...value.sessionsByPane, [paneId]: session.id } }))
    return paneId
  }, [runtime.sessionsByPane, setSnapshot])

  const splitActivePane = useCallback((direction: SplitDirection): string | undefined => {
    const current = snapshotRef.current
    const tab = current.tabs.find((candidate) => candidate.id === current.activeTabId)
    if (!tab) return undefined
    const newPaneId = crypto.randomUUID()
    const root = splitPaneInTree(tab.root, tab.activePaneId, direction, newPaneId)
    setSnapshot({ ...current, tabs: current.tabs.map((candidate) => candidate.id === tab.id ? { ...candidate, root, activePaneId: newPaneId } : candidate) })
    return newPaneId
  }, [setSnapshot])

  const createTab = useCallback((title = '新工作区', reference?: RestorableSessionRef): string => {
    const tab = createEmptyTab(title, reference)
    setSnapshot((current) => ({ ...current, tabs: [...current.tabs, tab], activeTabId: tab.id }))
    return tab.activePaneId
  }, [setSnapshot])

  const closePane = useCallback((tabId: string, paneId: string): string | undefined => {
    const current = snapshotRef.current
    const tab = current.tabs.find((candidate) => candidate.id === tabId)
    if (!tab) return undefined
    const sessionId = runtime.sessionsByPane[paneId]
    const closed = closePaneInTree(tab.root, paneId)
    if (!closed.root) {
      closeTabInternal(current, tabId, setSnapshot)
    } else {
      setSnapshot({ ...current, tabs: current.tabs.map((candidate) => candidate.id === tabId ? { ...candidate, root: closed.root!, activePaneId: closed.nextActivePaneId ?? leafNodes(closed.root!)[0].id } : candidate) })
    }
    setRuntime((value) => {
      const sessionsByPane = { ...value.sessionsByPane }; delete sessionsByPane[paneId]
      return { sessionsByPane }
    })
    return sessionId
  }, [runtime.sessionsByPane, setSnapshot])

  const closeTab = useCallback((tabId: string): string[] => {
    const current = snapshotRef.current
    const tab = current.tabs.find((candidate) => candidate.id === tabId)
    if (!tab) return []
    const paneIds = leafNodes(tab.root).map((leaf) => leaf.id)
    const sessionIds = paneIds.map((id) => runtime.sessionsByPane[id]).filter((id): id is string => Boolean(id))
    closeTabInternal(current, tabId, setSnapshot)
    setRuntime((value) => {
      const sessionsByPane = { ...value.sessionsByPane }; paneIds.forEach((id) => delete sessionsByPane[id])
      return { sessionsByPane }
    })
    return sessionIds
  }, [runtime.sessionsByPane, setSnapshot])

  const resizeSplit = useCallback((tabId: string, splitId: string, ratio: number) => {
    setSnapshot((current) => ({ ...current, tabs: current.tabs.map((tab) => tab.id === tabId ? { ...tab, root: resizeSplitInTree(tab.root, splitId, ratio) } : tab) }))
  }, [setSnapshot])

  const swapPanes = useCallback((tabId: string, paneIdA: string, paneIdB: string) => {
    setSnapshot((current) => ({
      ...current,
      tabs: current.tabs.map((tab) => (tab.id === tabId ? { ...tab, root: swapPanesInTree(tab.root, paneIdA, paneIdB) } : tab)),
    }))
  }, [setSnapshot])

  const removeTabWithoutClosing = useCallback((tabId: string): string[] => {
    const current = snapshotRef.current
    const tab = current.tabs.find((candidate) => candidate.id === tabId)
    if (!tab) return []
    const paneIds = leafNodes(tab.root).map((leaf) => leaf.id)
    const sessionIds = paneIds.map((id) => runtime.sessionsByPane[id]).filter((id): id is string => Boolean(id))
    const index = current.tabs.findIndex((candidate) => candidate.id === tabId)
    const tabs = current.tabs.filter((candidate) => candidate.id !== tabId)
    setSnapshot({
      ...current,
      tabs,
      activeTabId: current.activeTabId === tabId ? tabs[Math.min(index, tabs.length - 1)]?.id : current.activeTabId,
    })
    setRuntime((value) => {
      const sessionsByPane = { ...value.sessionsByPane }
      paneIds.forEach((id) => delete sessionsByPane[id])
      return { sessionsByPane }
    })
    return sessionIds
  }, [runtime.sessionsByPane, setSnapshot])

  const adoptTab = useCallback((tab: WorkspaceTab, sessionsByPane: Record<string, string>) => {
    setSnapshot((current) => {
      const remaining = current.tabs.filter((candidate) => candidate.id !== tab.id)
      return { ...current, tabs: [...remaining, tab], activeTabId: tab.id }
    })
    setRuntime((value) => ({
      sessionsByPane: { ...value.sessionsByPane, ...sessionsByPane },
    }))
  }, [setSnapshot])

  const reorderTab = useCallback((fromId: string, toId: string) => {
    setSnapshot((current) => {
      const from = current.tabs.findIndex((tab) => tab.id === fromId); const to = current.tabs.findIndex((tab) => tab.id === toId)
      if (from < 0 || to < 0 || from === to) return current
      const tabs = [...current.tabs]; const [moved] = tabs.splice(from, 1); tabs.splice(to, 0, moved)
      return { ...current, tabs }
    })
  }, [setSnapshot])

  const restoreRecentlyClosed = useCallback((index = 0) => {
    setSnapshot((current) => {
      const restored = current.recentlyClosed[index]
      if (!restored) return current
      const tab = { ...restored, id: crypto.randomUUID() }
      return { ...current, tabs: [...current.tabs, tab], activeTabId: tab.id, recentlyClosed: current.recentlyClosed.filter((_, itemIndex) => itemIndex !== index) }
    })
  }, [setSnapshot])

  const applyPaneTemplate = useCallback((panes: 1 | 2 | 4) => {
    const current = snapshotRef.current
    const tab = current.tabs.find((candidate) => candidate.id === current.activeTabId)
    if (!tab) return
    if (panes === 1) {
      const leaves = leafNodes(tab.root)
      if (leaves.length === 1) return
      const keeper = leaves.find((leaf) => runtime.sessionsByPane[leaf.id] || leaf.sessionRef) ?? leaves[0]
      if (leaves.some((leaf) => leaf.id !== keeper.id && (runtime.sessionsByPane[leaf.id] || leaf.sessionRef))) return
      setSnapshot({ ...current, tabs: current.tabs.map((candidate) => candidate.id === tab.id ? { ...candidate, root: keeper, activePaneId: keeper.id } : candidate) })
      return
    }
    if (countPanes(tab.root) !== 1) return
    let root = splitPaneInTree(tab.root, tab.activePaneId, 'horizontal')
    if (panes === 4 && root.type === 'split') {
      root = { ...root, children: [splitPaneInTree(root.children[0], leafNodes(root.children[0])[0].id, 'vertical'), splitPaneInTree(root.children[1], leafNodes(root.children[1])[0].id, 'vertical')] }
    }
    setSnapshot({ ...current, tabs: current.tabs.map((candidate) => candidate.id === tab.id ? { ...candidate, root, activePaneId: leafNodes(root)[0].id } : candidate) })
  }, [runtime.sessionsByPane, setSnapshot])

  return {
    snapshot, runtime, loaded, warning, error, activeTab,
    activateTab, activatePane, attachSession, splitActivePane, createTab, closePane, closeTab,
    resizeSplit, swapPanes, removeTabWithoutClosing, adoptTab, reorderTab, restoreRecentlyClosed, applyPaneTemplate,
  }
}

function closeTabInternal(
  current: WorkspaceSnapshot,
  tabId: string,
  setSnapshot: (value: WorkspaceSnapshot | ((current: WorkspaceSnapshot) => WorkspaceSnapshot)) => void,
): void {
  const index = current.tabs.findIndex((tab) => tab.id === tabId)
  if (index < 0) return
  const closed = current.tabs[index]
  const tabs = current.tabs.filter((tab) => tab.id !== tabId)
  const recoverable = leafNodes(closed.root).some((leaf) => leaf.sessionRef)
  setSnapshot({
    ...current,
    tabs,
    activeTabId: current.activeTabId === tabId ? tabs[Math.min(index, tabs.length - 1)]?.id : current.activeTabId,
    recentlyClosed: recoverable ? [closed, ...current.recentlyClosed].slice(0, MAX_RECENTLY_CLOSED_TABS) : current.recentlyClosed,
  })
}
