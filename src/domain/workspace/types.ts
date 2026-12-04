import type { SessionBackendKind } from '../session/types'

export const WORKSPACE_SCHEMA_VERSION = 2
export const MAX_WORKSPACE_PANES = 10
export const MAX_RECENTLY_CLOSED_TABS = 8
export const MIN_SPLIT_RATIO = 0.2
export const MAX_SPLIT_RATIO = 0.8

export type SplitDirection = 'horizontal' | 'vertical'

export interface ReconnectPolicy {
  enabled: boolean
  maxAttempts: number
  baseDelaySeconds: number
}

export interface RestorableSessionRef {
  backendType?: SessionBackendKind
  connectionId?: string
  localProfileId?: string
  serialProfileId?: string
  title?: string
  reconnect: ReconnectPolicy
}

export type PaneNode =
  | { type: 'leaf'; id: string; sessionRef?: RestorableSessionRef }
  | {
      type: 'split'
      id: string
      direction: SplitDirection
      ratio: number
      children: [PaneNode, PaneNode]
    }

export interface WorkspaceTab {
  id: string
  title: string
  root: PaneNode
  activePaneId: string
}

export interface WorkspaceSnapshot {
  schemaVersion: number
  tabs: WorkspaceTab[]
  activeTabId?: string
  recentlyClosed: WorkspaceTab[]
}

export interface WorkspaceRuntime {
  sessionsByPane: Record<string, string>
}

export function emptyWorkspace(): WorkspaceSnapshot {
  return { schemaVersion: WORKSPACE_SCHEMA_VERSION, tabs: [], recentlyClosed: [] }
}

export function createEmptyTab(title = '新工作区', sessionRef?: RestorableSessionRef): WorkspaceTab {
  const paneId = crypto.randomUUID()
  return {
    id: crypto.randomUUID(),
    title,
    root: { type: 'leaf', id: paneId, sessionRef },
    activePaneId: paneId,
  }
}

export function leafNodes(node: PaneNode): Array<Extract<PaneNode, { type: 'leaf' }>> {
  return node.type === 'leaf' ? [node] : [...leafNodes(node.children[0]), ...leafNodes(node.children[1])]
}

export function countPanes(node: PaneNode): number {
  return leafNodes(node).length
}

export function findLeaf(node: PaneNode, paneId: string): Extract<PaneNode, { type: 'leaf' }> | undefined {
  return leafNodes(node).find((pane) => pane.id === paneId)
}

export function updateLeaf(
  node: PaneNode,
  paneId: string,
  update: (leaf: Extract<PaneNode, { type: 'leaf' }>) => Extract<PaneNode, { type: 'leaf' }>,
): PaneNode {
  if (node.type === 'leaf') return node.id === paneId ? update(node) : node
  return { ...node, children: [updateLeaf(node.children[0], paneId, update), updateLeaf(node.children[1], paneId, update)] }
}

export function splitPane(
  root: PaneNode,
  paneId: string,
  direction: SplitDirection,
  newPaneId: string = crypto.randomUUID(),
): PaneNode {
  if (countPanes(root) >= MAX_WORKSPACE_PANES) throw workspaceError('PANE-LIMIT-REACHED', '单个工作区最多支持 10 个窗格')
  let found = false
  const next = replaceNode(root, paneId, (leaf) => {
    found = true
    return {
      type: 'split',
      id: crypto.randomUUID(),
      direction,
      ratio: 0.5,
      children: [leaf, { type: 'leaf', id: newPaneId }],
    }
  })
  if (!found) throw workspaceError('WORKSPACE-RESTORE-FAILED', '活动窗格不存在')
  return next
}

export function closePane(root: PaneNode, paneId: string): { root?: PaneNode; nextActivePaneId?: string } {
  if (root.type === 'leaf') return root.id === paneId ? {} : { root, nextActivePaneId: root.id }
  const leftLeaves = leafNodes(root.children[0])
  const rightLeaves = leafNodes(root.children[1])
  if (leftLeaves.some((leaf) => leaf.id === paneId)) {
    const reduced = closePane(root.children[0], paneId)
    if (!reduced.root) return { root: root.children[1], nextActivePaneId: rightLeaves[0]?.id }
    return { root: { ...root, children: [reduced.root, root.children[1]] }, nextActivePaneId: reduced.nextActivePaneId }
  }
  if (rightLeaves.some((leaf) => leaf.id === paneId)) {
    const reduced = closePane(root.children[1], paneId)
    if (!reduced.root) return { root: root.children[0], nextActivePaneId: leftLeaves.at(-1)?.id }
    return { root: { ...root, children: [root.children[0], reduced.root] }, nextActivePaneId: reduced.nextActivePaneId }
  }
  return { root, nextActivePaneId: leafNodes(root)[0]?.id }
}

export function resizeSplit(root: PaneNode, splitId: string, ratio: number): PaneNode {
  const safeRatio = Math.min(MAX_SPLIT_RATIO, Math.max(MIN_SPLIT_RATIO, ratio))
  if (root.type === 'leaf') return root
  if (root.id === splitId) return { ...root, ratio: safeRatio }
  return { ...root, children: [resizeSplit(root.children[0], splitId, safeRatio), resizeSplit(root.children[1], splitId, safeRatio)] }
}

export function swapPanes(root: PaneNode, paneIdA: string, paneIdB: string): PaneNode {
  if (paneIdA === paneIdB) return root
  const leafA = findLeaf(root, paneIdA)
  const leafB = findLeaf(root, paneIdB)
  if (!leafA || !leafB) return root
  const replace = (node: PaneNode): PaneNode => {
    if (node.type === 'leaf') {
      if (node.id === paneIdA) return leafB
      if (node.id === paneIdB) return leafA
      return node
    }
    return { ...node, children: [replace(node.children[0]), replace(node.children[1])] }
  }
  return replace(root)
}

export function sanitizeWorkspace(value: unknown): WorkspaceSnapshot {
  if (!value || typeof value !== 'object') return emptyWorkspace()
  const input = value as Partial<WorkspaceSnapshot>
  if ((input.schemaVersion !== 1 && input.schemaVersion !== WORKSPACE_SCHEMA_VERSION) || !Array.isArray(input.tabs)) return emptyWorkspace()
  const tabs = input.tabs.map(sanitizeTab).filter((tab): tab is WorkspaceTab => Boolean(tab))
  const recentlyClosed = Array.isArray(input.recentlyClosed)
    ? input.recentlyClosed.map(sanitizeTab).filter((tab): tab is WorkspaceTab => Boolean(tab)).slice(0, MAX_RECENTLY_CLOSED_TABS)
    : []
  return {
    schemaVersion: WORKSPACE_SCHEMA_VERSION,
    tabs,
    activeTabId: tabs.some((tab) => tab.id === input.activeTabId) ? input.activeTabId : tabs[0]?.id,
    recentlyClosed,
  }
}

export function persistedWorkspace(snapshot: WorkspaceSnapshot): WorkspaceSnapshot {
  return sanitizeWorkspace(JSON.parse(JSON.stringify(snapshot)) as unknown)
}

function sanitizeTab(value: unknown): WorkspaceTab | undefined {
  if (!value || typeof value !== 'object') return undefined
  const input = value as Partial<WorkspaceTab>
  if (typeof input.id !== 'string' || typeof input.title !== 'string') return undefined
  const root = sanitizeNode(input.root, 0)
  if (!root || countPanes(root) > MAX_WORKSPACE_PANES) return undefined
  const activePaneId = typeof input.activePaneId === 'string' && findLeaf(root, input.activePaneId)
    ? input.activePaneId
    : leafNodes(root)[0]?.id
  return activePaneId ? { id: input.id, title: input.title.slice(0, 128), root, activePaneId } : undefined
}

function sanitizeNode(value: unknown, depth: number): PaneNode | undefined {
  if (!value || typeof value !== 'object' || depth > MAX_WORKSPACE_PANES) return undefined
  const input = value as Partial<PaneNode>
  if (input.type === 'leaf' && typeof input.id === 'string') {
    const reference = sanitizeReference(input.sessionRef)
    return { type: 'leaf', id: input.id, ...(reference ? { sessionRef: reference } : {}) }
  }
  if (input.type !== 'split' || typeof input.id !== 'string' || !Array.isArray(input.children) || input.children.length !== 2) return undefined
  const left = sanitizeNode(input.children[0], depth + 1)
  const right = sanitizeNode(input.children[1], depth + 1)
  if (!left || !right) return undefined
  return {
    type: 'split', id: input.id,
    direction: input.direction === 'vertical' ? 'vertical' : 'horizontal',
    ratio: Math.min(MAX_SPLIT_RATIO, Math.max(MIN_SPLIT_RATIO, typeof input.ratio === 'number' ? input.ratio : 0.5)),
    children: [left, right],
  }
}

function sanitizeReference(value: unknown): RestorableSessionRef | undefined {
  if (!value || typeof value !== 'object') return undefined
  const input = value as Partial<RestorableSessionRef>
  const reconnect: ReconnectPolicy = {
    enabled: input.reconnect?.enabled === true,
    maxAttempts: clampInteger(input.reconnect?.maxAttempts, 1, 10, 3),
    baseDelaySeconds: clampInteger(input.reconnect?.baseDelaySeconds, 1, 30, 2),
  }
  const title = typeof input.title === 'string' ? input.title.slice(0, 128) : undefined
  if (input.backendType === 'localPty') {
    if (typeof input.localProfileId !== 'string' || !input.localProfileId.trim()) return undefined
    return {
      backendType: 'localPty',
      localProfileId: input.localProfileId.trim().slice(0, 128),
      ...(title ? { title } : {}),
      reconnect,
    }
  }
  if (input.backendType === 'serial') {
    if (typeof input.serialProfileId !== 'string' || !input.serialProfileId.trim()) return undefined
    return {
      backendType: 'serial',
      serialProfileId: input.serialProfileId.trim().slice(0, 128),
      ...(title ? { title } : {}),
      reconnect,
    }
  }
  if (typeof input.connectionId !== 'string' || !input.connectionId.trim()) return undefined
  return {
    backendType: 'ssh',
    connectionId: input.connectionId,
    ...(title ? { title } : {}),
    reconnect,
  }
}

function replaceNode(node: PaneNode, paneId: string, replacement: (leaf: Extract<PaneNode, { type: 'leaf' }>) => PaneNode): PaneNode {
  if (node.type === 'leaf') return node.id === paneId ? replacement(node) : node
  return { ...node, children: [replaceNode(node.children[0], paneId, replacement), replaceNode(node.children[1], paneId, replacement)] }
}

function clampInteger(value: unknown, minimum: number, maximum: number, fallback: number): number {
  return typeof value === 'number' && Number.isInteger(value) ? Math.min(maximum, Math.max(minimum, value)) : fallback
}

function workspaceError(code: string, message: string): Error & { code: string } {
  return Object.assign(new Error(message), { code })
}
