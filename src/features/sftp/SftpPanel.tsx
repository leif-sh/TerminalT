import {
  Suspense,
  lazy,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent,
  type FormEvent,
  type MouseEvent,
} from 'react'
import { open } from '@tauri-apps/plugin-dialog'
import { Icon } from '../../components/Icon'
import { ErrorDetails } from '../../components/ErrorDetails'
import type {
  LocalDirectoryEntry,
  LocalDirectoryListing,
  RemoteDirectoryEntry,
  RemoteDirectoryListing,
  RemoteWatchConflictAction,
  RemoteWatchEntry,
  SftpBookmark,
  SftpSortDirection,
  SftpSortKey,
  TransferConflictAction,
  TransferConflictPolicy,
  TransferConflictPromptPayload,
  TransferTask,
} from '../../domain/sftp/types'
import type { SessionState } from '../../domain/session/types'
import {
  cancelTransfer,
  changeRemoteOwnership,
  changeRemotePermissions,
  clearCompletedTransfers,
  closeRemoteWatch,
  createLocalDirectory,
  createRemoteDirectory,
  createRemoteSymlink,
  deleteRemoteEntries,
  deleteSftpBookmark,
  listLocalDirectory,
  listRemoteDirectory,
  listRemoteWatches,
  listSftpBookmarks,
  listTransferTasks,
  listenToRemoteWatchStatus,
  listenToTransferConflict,
  listenToTransferProgress,
  normalizeCommandError,
  openRemoteInExternalEditor,
  pauseAllTransfers,
  pauseTransfer,
  readRemoteText,
  renameRemoteEntry,
  resolveRemoteWatchConflict,
  respondTransferConflict,
  resumeAllTransfers,
  resumeTransfer,
  saveSftpBookmark,
  setTransferBandwidthLimit,
  setTransferConcurrency,
  startTransfer,
  type AppCommandError,
} from '../../lib/ipc'
import type { RemoteTextFile } from '../../domain/operations/types'
const RemoteCodeEditor = lazy(() =>
  import('./RemoteCodeEditor').then((module) => ({ default: module.RemoteCodeEditor })),
)
import {
  filterAndSortLocalEntries,
  filterAndSortRemoteEntries,
  mergeDirectoryPage,
} from './viewState'

interface SftpPanelProps {
  session: SessionState
  visible: boolean
  onClose: () => void
  defaultDownloadDirectory?: string
  defaultBandwidthLimitKbps?: number
  transferMaxConcurrency?: number
  connectionId?: string
  terminalCwd?: string
}

type Dialog = 'create' | 'rename' | 'delete' | 'permissions' | 'symlink' | 'ownership' | 'createLocal'
type SftpViewMode = 'tree' | 'directory' | 'dual'

const ACTIVE_TRANSFER_STATUSES = new Set([
  'queued',
  'scanning',
  'running',
  'paused',
  'waiting-conflict',
])

const INTERNAL_DRAG_MIME = 'application/x-terminalt-sftp'

interface InternalDragPayload {
  kind: 'remote' | 'local'
  paths: string[]
}

function formatSize(size: number): string {
  if (size < 1024) return `${size} B`
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`
  if (size < 1024 * 1024 * 1024) return `${(size / 1024 / 1024).toFixed(1)} MB`
  return `${(size / 1024 / 1024 / 1024).toFixed(1)} GB`
}

function pathArray(value: string | string[] | null): string[] {
  if (!value) return []
  return Array.isArray(value) ? value : [value]
}

export function SftpPanel({
  session,
  visible,
  onClose,
  defaultDownloadDirectory,
  defaultBandwidthLimitKbps = 0,
  transferMaxConcurrency = 3,
  connectionId,
  terminalCwd,
}: SftpPanelProps) {
  const [viewMode, setViewMode] = useState<SftpViewMode>('tree')
  const [listing, setListing] = useState<RemoteDirectoryListing>()
  const [treeRootPath, setTreeRootPath] = useState<string>()
  const [treeListings, setTreeListings] = useState<Map<string, RemoteDirectoryListing>>(() => new Map())
  const [expandedPaths, setExpandedPaths] = useState<Set<string>>(() => new Set())
  const [treeLoadingPaths, setTreeLoadingPaths] = useState<Set<string>>(() => new Set())
  const [path, setPath] = useState('')
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<AppCommandError>()
  const [notice, setNotice] = useState<string>()
  const [selectedPaths, setSelectedPaths] = useState<Set<string>>(() => new Set())
  const [selectionAnchor, setSelectionAnchor] = useState<number>()

  const [filterQuery, setFilterQuery] = useState('')
  const [sortKey, setSortKey] = useState<SftpSortKey>('name')
  const [sortDirection, setSortDirection] = useState<SftpSortDirection>('asc')

  const [followCwd, setFollowCwd] = useState(false)
  const lastFollowedCwdRef = useRef<string | undefined>(undefined)

  const [bookmarksOpen, setBookmarksOpen] = useState(false)
  const [bookmarks, setBookmarks] = useState<SftpBookmark[]>([])
  const [bookmarkLabel, setBookmarkLabel] = useState('')
  const [bookmarkScoped, setBookmarkScoped] = useState(true)

  const [localListing, setLocalListing] = useState<LocalDirectoryListing>()
  const [localPathInput, setLocalPathInput] = useState('')
  const [localFilterQuery, setLocalFilterQuery] = useState('')
  const [localSelectedPaths, setLocalSelectedPaths] = useState<Set<string>>(() => new Set())
  const [localLoading, setLocalLoading] = useState(false)
  const [localDragOver, setLocalDragOver] = useState(false)
  const [draggingRemoteQuickDrop, setDraggingRemoteQuickDrop] = useState(false)

  const [dialog, setDialog] = useState<Dialog>()
  const [name, setName] = useState('')
  const [symlinkTarget, setSymlinkTarget] = useState('')
  const [chownUid, setChownUid] = useState('')
  const [chownGid, setChownGid] = useState('')
  const [mode, setMode] = useState(0o755)
  const [recursive, setRecursive] = useState(false)

  const [conflictPolicy, setConflictPolicy] = useState<TransferConflictPolicy>('ask')
  const [concurrency, setConcurrency] = useState(transferMaxConcurrency)
  const [taskSpeedDrafts, setTaskSpeedDrafts] = useState<Record<string, string>>({})
  const [mutating, setMutating] = useState(false)
  const [dragging, setDragging] = useState(false)
  const [tasks, setTasks] = useState<TransferTask[]>([])
  const [conflictQueue, setConflictQueue] = useState<TransferConflictPromptPayload[]>([])
  const [applyConflictToAll, setApplyConflictToAll] = useState(false)
  const [resolvingConflict, setResolvingConflict] = useState(false)

  const [editor, setEditor] = useState<RemoteTextFile>()
  const [watches, setWatches] = useState<RemoteWatchEntry[]>([])

  const panelRef = useRef<HTMLElement>(null)
  const internalDragRef = useRef<InternalDragPayload | undefined>(undefined)

  useEffect(() => {
    setConcurrency(transferMaxConcurrency)
  }, [transferMaxConcurrency])

  const showNotice = useCallback((text: string) => {
    setNotice(text)
    window.setTimeout(() => {
      setNotice((current) => (current === text ? undefined : current))
    }, 2400)
  }, [])

  const visibleEntries = useMemo(
    () => filterAndSortRemoteEntries(listing?.entries ?? [], filterQuery, sortKey, sortDirection),
    [listing?.entries, filterQuery, sortKey, sortDirection],
  )

  const visibleLocalEntries = useMemo(
    () => filterAndSortLocalEntries(localListing?.entries ?? [], localFilterQuery, sortKey, sortDirection),
    [localListing?.entries, localFilterQuery, sortKey, sortDirection],
  )

  const selected = useMemo(
    () => (listing?.entries ?? []).filter((entry) => selectedPaths.has(entry.path)),
    [listing, selectedPaths],
  )

  const selectedLocal = useMemo(
    () => (localListing?.entries ?? []).filter((entry) => localSelectedPaths.has(entry.path)),
    [localListing, localSelectedPaths],
  )

  const browse = useCallback(async (target?: string, cursor?: string, resetTreeRoot = false) => {
    if (session.status !== 'connected') return
    setLoading(true)
    setError(undefined)
    try {
      const next = await listRemoteDirectory(session.id, target, cursor)
      setListing((current) => (cursor && current?.path === next.path
        ? { ...next, entries: [...current.entries, ...next.entries] }
        : next))
      setTreeListings((current) => {
        const updated = new Map(current)
        updated.set(next.path, mergeDirectoryPage(updated.get(next.path), next, cursor))
        return updated
      })
      setTreeRootPath((current) => (resetTreeRoot || !current ? next.path : current))
      if (resetTreeRoot) setExpandedPaths(new Set())
      setPath(next.path)
      if (!cursor) {
        const available = new Set(next.entries.map((entry) => entry.path))
        setSelectedPaths((current) => new Set([...current].filter((entry) => available.has(entry))))
        setSelectionAnchor(undefined)
      }
    } catch (cause) {
      setError(normalizeCommandError(cause))
    } finally {
      setLoading(false)
    }
  }, [session.id, session.status])

  const browseLocal = useCallback(async (target?: string) => {
    setLocalLoading(true)
    setError(undefined)
    try {
      const next = await listLocalDirectory(target)
      setLocalListing(next)
      setLocalPathInput(next.path)
      const available = new Set(next.entries.map((entry) => entry.path))
      setLocalSelectedPaths((current) => new Set([...current].filter((item) => available.has(item))))
    } catch (cause) {
      setError(normalizeCommandError(cause))
    } finally {
      setLocalLoading(false)
    }
  }, [])

  useEffect(() => {
    if (!visible) return
    void listTransferTasks(session.id).then(setTasks).catch((cause) => setError(normalizeCommandError(cause)))
    void listSftpBookmarks(connectionId).then(setBookmarks).catch(() => {})
    void listRemoteWatches(session.id).then(setWatches).catch(() => {})
  }, [session.id, connectionId, visible])

  useEffect(() => {
    if (visible && !listing && !loading && !error && session.status === 'connected') void browse()
  }, [visible, listing, loading, error, session.status, browse])

  useEffect(() => {
    if (visible && viewMode === 'dual' && !localListing && !localLoading) {
      void browseLocal(defaultDownloadDirectory || undefined)
    }
  }, [visible, viewMode, localListing, localLoading, defaultDownloadDirectory, browseLocal])

  // Follow Terminal CWD (OSC 7)
  useEffect(() => {
    if (!visible || !followCwd || !terminalCwd || session.status !== 'connected') return
    if (terminalCwd === lastFollowedCwdRef.current) return
    const timer = window.setTimeout(() => {
      lastFollowedCwdRef.current = terminalCwd
      if (listing?.path === terminalCwd) return
      void browse(terminalCwd, undefined, viewMode === 'tree')
    }, 250)
    return () => window.clearTimeout(timer)
  }, [visible, followCwd, terminalCwd, session.status, listing?.path, viewMode, browse])

  useEffect(() => {
    let disposeProgress: (() => void) | undefined
    let disposeConflict: (() => void) | undefined
    let disposeWatch: (() => void) | undefined
    let active = true

    void listenToTransferProgress(({ task }) => {
      if (task.sessionId !== session.id) return
      setTasks((current) => [task, ...current.filter((item) => item.id !== task.id)])
      if (!ACTIVE_TRANSFER_STATUSES.has(task.status) || task.status !== 'waiting-conflict') {
        setConflictQueue((queue) => queue.filter((item) => item.taskId !== task.id || task.status === 'waiting-conflict'))
      }
      if (task.status === 'completed' && task.direction === 'upload' && listing) {
        void browse(listing.path)
      }
      if (task.status === 'completed' && task.direction === 'download' && localListing) {
        void browseLocal(localListing.path)
      }
    }).then((value) => {
      if (active) disposeProgress = value
      else value()
    })

    void listenToTransferConflict((payload) => {
      if (payload.sessionId !== session.id) return
      setConflictQueue((queue) => [...queue.filter((item) => item.promptId !== payload.promptId), payload])
    }).then((value) => {
      if (active) disposeConflict = value
      else value()
    })

    void listenToRemoteWatchStatus(({ entry }) => {
      if (entry.sessionId !== session.id) return
      setWatches((current) => {
        if (entry.status === 'closed') return current.filter((item) => item.watchId !== entry.watchId)
        return [entry, ...current.filter((item) => item.watchId !== entry.watchId)]
      })
    }).then((value) => {
      if (active) disposeWatch = value
      else value()
    })

    return () => {
      active = false
      disposeProgress?.()
      disposeConflict?.()
      disposeWatch?.()
    }
  }, [session.id, listing, localListing, browse, browseLocal])

  const submitPath = (event: FormEvent) => {
    event.preventDefault()
    if (path.trim()) void browse(path.trim(), undefined, viewMode === 'tree')
  }

  const submitLocalPath = (event: FormEvent) => {
    event.preventDefault()
    void browseLocal(localPathInput.trim())
  }

  const loadTreeDirectory = useCallback(async (target: string, cursor?: string) => {
    if (session.status !== 'connected') return
    setTreeLoadingPaths((current) => new Set(current).add(target))
    setError(undefined)
    try {
      const next = await listRemoteDirectory(session.id, target, cursor)
      setTreeListings((current) => {
        const updated = new Map(current)
        updated.set(next.path, mergeDirectoryPage(updated.get(next.path), next, cursor))
        return updated
      })
    } catch (cause) {
      setError(normalizeCommandError(cause))
    } finally {
      setTreeLoadingPaths((current) => { const next = new Set(current); next.delete(target); return next })
    }
  }, [session.id, session.status])

  const toggleTreeDirectory = async (entry: RemoteDirectoryEntry) => {
    if (expandedPaths.has(entry.path)) {
      setExpandedPaths((current) => { const next = new Set(current); next.delete(entry.path); return next })
      return
    }
    setExpandedPaths((current) => new Set(current).add(entry.path))
    if (!treeListings.has(entry.path)) await loadTreeDirectory(entry.path)
  }

  const focusTreeDirectory = async (entry: RemoteDirectoryEntry) => {
    let next = treeListings.get(entry.path)
    if (!next && session.status === 'connected') {
      setTreeLoadingPaths((current) => new Set(current).add(entry.path))
      try {
        next = await listRemoteDirectory(session.id, entry.path)
        const loaded = next
        setTreeListings((current) => new Map(current).set(loaded.path, loaded))
      } catch (cause) {
        setError(normalizeCommandError(cause))
      } finally {
        setTreeLoadingPaths((current) => { const updated = new Set(current); updated.delete(entry.path); return updated })
      }
    }
    if (!next) return
    setListing(next)
    setPath(next.path)
    setExpandedPaths((current) => new Set(current).add(entry.path))
    setSelectedPaths(new Set())
    setSelectionAnchor(undefined)
  }

  const chooseTreeEntry = (event: MouseEvent, entry: RemoteDirectoryEntry, parent: RemoteDirectoryListing) => {
    setListing(parent)
    setPath(parent.path)
    if (event.ctrlKey || event.metaKey) {
      setSelectedPaths((current) => {
        const next = new Set(current)
        if (next.has(entry.path)) next.delete(entry.path); else next.add(entry.path)
        return next
      })
    } else {
      setSelectedPaths(new Set([entry.path]))
    }
    setSelectionAnchor(undefined)
  }

  const chooseEntry = (event: MouseEvent, entry: RemoteDirectoryEntry, index: number) => {
    if (event.shiftKey && selectionAnchor !== undefined) {
      const [start, end] = [selectionAnchor, index].sort((left, right) => left - right)
      setSelectedPaths(new Set(visibleEntries.slice(start, end + 1).map((item) => item.path)))
    } else if (event.ctrlKey || event.metaKey) {
      setSelectedPaths((current) => {
        const next = new Set(current)
        if (next.has(entry.path)) next.delete(entry.path)
        else next.add(entry.path)
        return next
      })
      setSelectionAnchor(index)
    } else {
      setSelectedPaths(new Set([entry.path]))
      setSelectionAnchor(index)
    }
  }

  const chooseLocalEntry = (event: MouseEvent, entry: LocalDirectoryEntry) => {
    if (event.ctrlKey || event.metaKey) {
      setLocalSelectedPaths((current) => {
        const next = new Set(current)
        if (next.has(entry.path)) next.delete(entry.path)
        else next.add(entry.path)
        return next
      })
    } else {
      setLocalSelectedPaths(new Set([entry.path]))
    }
  }

  const openDialog = (kind: Dialog) => {
    setName(kind === 'rename' ? selected[0]?.name ?? '' : '')
    setSymlinkTarget(selected[0]?.path ?? '')
    setChownUid(selected[0]?.uid !== undefined ? String(selected[0].uid) : '')
    setChownGid(selected[0]?.gid !== undefined ? String(selected[0].gid) : '')
    setMode(selected[0]?.permissionMode ?? 0o755)
    setRecursive(false)
    setDialog(kind)
  }

  const submitOperation = async (event: FormEvent) => {
    event.preventDefault()
    if (!dialog) return
    if (dialog === 'createLocal') {
      if (!localListing || !name.trim()) return
      setMutating(true)
      setError(undefined)
      try {
        await createLocalDirectory(localListing.path, name.trim())
        setDialog(undefined)
        await browseLocal(localListing.path)
      } catch (cause) {
        setError(normalizeCommandError(cause))
        setDialog(undefined)
      } finally {
        setMutating(false)
      }
      return
    }
    if (!listing) return
    setMutating(true)
    setError(undefined)
    try {
      if (dialog === 'create') await createRemoteDirectory(session.id, listing.path, name)
      if (dialog === 'rename' && selected.length === 1) await renameRemoteEntry(session.id, selected[0].path, name)
      if (dialog === 'delete') await deleteRemoteEntries(session.id, selected.map((entry) => entry.path), recursive)
      if (dialog === 'permissions') await changeRemotePermissions(session.id, selected.map((entry) => entry.path), mode, recursive)
      if (dialog === 'symlink') await createRemoteSymlink(session.id, listing.path, name.trim(), symlinkTarget.trim())
      if (dialog === 'ownership') {
        const uid = chownUid.trim() ? Number(chownUid.trim()) : undefined
        const gid = chownGid.trim() ? Number(chownGid.trim()) : undefined
        if ((uid !== undefined && !Number.isInteger(uid)) || (gid !== undefined && !Number.isInteger(gid))) {
          throw new Error('UID 和 GID 必须是非负整数')
        }
        await changeRemoteOwnership(session.id, selected.map((entry) => entry.path), uid, gid, recursive)
      }
      setDialog(undefined)
      setSelectedPaths(new Set())
      await browse(listing.path)
    } catch (cause) {
      setError(normalizeCommandError(cause))
      setDialog(undefined)
    } finally {
      setMutating(false)
    }
  }

  const enqueueUpload = useCallback(async (sources: string[]) => {
    if (!listing || sources.length === 0) return
    try {
      await startTransfer(session.id, 'upload', sources, listing.path, conflictPolicy, defaultBandwidthLimitKbps)
    } catch (cause) {
      setError(normalizeCommandError(cause))
    }
  }, [listing, session.id, conflictPolicy, defaultBandwidthLimitKbps])

  const enqueueDownload = useCallback(async (sources: string[], targetDirectory: string) => {
    if (sources.length === 0 || !targetDirectory) return
    try {
      await startTransfer(session.id, 'download', sources, targetDirectory, conflictPolicy, defaultBandwidthLimitKbps)
    } catch (cause) {
      setError(normalizeCommandError(cause))
    }
  }, [session.id, conflictPolicy, defaultBandwidthLimitKbps])

  useEffect(() => {
    if (!visible || !listing || !('__TAURI_INTERNALS__' in window)) return
    let dispose: (() => void) | undefined
    let active = true
    void import('@tauri-apps/api/window').then(({ getCurrentWindow }) => getCurrentWindow().onDragDropEvent(async ({ payload }) => {
      if (!active) return
      if (payload.type === 'leave') {
        setDragging(false)
        return
      }
      const bounds = panelRef.current?.getBoundingClientRect()
      if (!bounds) return
      const scale = await getCurrentWindow().scaleFactor()
      const x = payload.position.x / scale
      const y = payload.position.y / scale
      const inside = x >= bounds.left && x <= bounds.right && y >= bounds.top && y <= bounds.bottom
      setDragging(inside)
      if (inside && payload.type === 'drop') {
        setDragging(false)
        await enqueueUpload(payload.paths)
      }
    })).then((unlisten) => {
      if (active) dispose = unlisten
      else unlisten()
    })
    return () => { active = false; dispose?.() }
  }, [visible, listing, enqueueUpload])

  const uploadFiles = async () => enqueueUpload(pathArray(await open({ multiple: true, directory: false })))
  const uploadDirectory = async () => enqueueUpload(pathArray(await open({ multiple: true, directory: true })))

  const download = async () => {
    if (selected.length === 0) return
    if (viewMode === 'dual' && localListing?.path) {
      await enqueueDownload(selected.map((entry) => entry.path), localListing.path)
      return
    }
    const target = await open({ directory: true, multiple: false, defaultPath: defaultDownloadDirectory })
    if (!target || Array.isArray(target)) return
    await enqueueDownload(selected.map((entry) => entry.path), target)
  }

  const retry = async (task: TransferTask) => {
    try {
      await startTransfer(
        session.id,
        task.direction,
        task.sources,
        task.targetDirectory,
        conflictPolicy,
        task.bandwidthLimitKbps || defaultBandwidthLimitKbps,
      )
    } catch (cause) {
      setError(normalizeCommandError(cause))
    }
  }

  const readInternalDrag = (event: DragEvent): InternalDragPayload | undefined => {
    const raw = event.dataTransfer.getData(INTERNAL_DRAG_MIME)
    if (raw) {
      try {
        return JSON.parse(raw) as InternalDragPayload
      } catch {
        // ignore
      }
    }
    return internalDragRef.current
  }

  const startRemoteDrag = (event: DragEvent, entry: RemoteDirectoryEntry) => {
    const paths = selectedPaths.has(entry.path) ? selected.map((item) => item.path) : [entry.path]
    const payload: InternalDragPayload = { kind: 'remote', paths }
    internalDragRef.current = payload
    event.dataTransfer.effectAllowed = 'copy'
    event.dataTransfer.setData(INTERNAL_DRAG_MIME, JSON.stringify(payload))
    event.dataTransfer.setData('text/plain', paths.join('\n'))
    setDraggingRemoteQuickDrop(true)
  }

  const startLocalDrag = (event: DragEvent, entry: LocalDirectoryEntry) => {
    const paths = localSelectedPaths.has(entry.path) ? selectedLocal.map((item) => item.path) : [entry.path]
    const payload: InternalDragPayload = { kind: 'local', paths }
    internalDragRef.current = payload
    event.dataTransfer.effectAllowed = 'copy'
    event.dataTransfer.setData(INTERNAL_DRAG_MIME, JSON.stringify(payload))
    event.dataTransfer.setData('text/plain', paths.join('\n'))
  }

  const endInternalDrag = () => {
    internalDragRef.current = undefined
    setDraggingRemoteQuickDrop(false)
    setLocalDragOver(false)
    setDragging(false)
  }

  const dropOnRemote = (event: DragEvent) => {
    event.preventDefault()
    setDragging(false)
    const internal = readInternalDrag(event)
    internalDragRef.current = undefined
    setDraggingRemoteQuickDrop(false)
    if (internal?.kind === 'local' && internal.paths.length > 0) {
      void enqueueUpload(internal.paths)
      return
    }
    const paths = [...event.dataTransfer.files]
      .map((file) => (file as File & { path?: string }).path)
      .filter((value): value is string => Boolean(value))
    if (paths.length === 0) {
      setError({ code: 'LOCAL-DROP-UNAVAILABLE', category: 'validation', message: '当前平台未提供拖入对象的本地路径，请使用上传按钮', retryable: false })
      return
    }
    void enqueueUpload(paths)
  }

  const dropOnLocal = (event: DragEvent) => {
    event.preventDefault()
    setLocalDragOver(false)
    const internal = readInternalDrag(event)
    internalDragRef.current = undefined
    setDraggingRemoteQuickDrop(false)
    if (internal?.kind === 'remote' && internal.paths.length > 0 && localListing?.path) {
      void enqueueDownload(internal.paths, localListing.path)
    }
  }

  const quickDropDownload = (event: DragEvent) => {
    event.preventDefault()
    setDraggingRemoteQuickDrop(false)
    const internal = readInternalDrag(event)
    internalDragRef.current = undefined
    if (internal?.kind === 'remote' && internal.paths.length > 0 && defaultDownloadDirectory) {
      void enqueueDownload(internal.paths, defaultDownloadDirectory)
    }
  }

  const activeCount = tasks.filter((task) => ACTIVE_TRANSFER_STATUSES.has(task.status)).length
  const runningCount = tasks.filter((task) => ['queued', 'scanning', 'running'].includes(task.status)).length
  const pausedCount = tasks.filter((task) => task.status === 'paused').length
  const currentConflict = conflictQueue[0]

  const clearFinished = async () => {
    try {
      await clearCompletedTransfers(session.id)
      setTasks((current) => current.filter((task) => ACTIVE_TRANSFER_STATUSES.has(task.status)))
    } catch (cause) {
      setError(normalizeCommandError(cause))
    }
  }

  const editSelected = async () => {
    if (selected.length !== 1 || selected[0].kind !== 'file') return
    try {
      setEditor(await readRemoteText(session.id, selected[0].path))
    } catch (cause) {
      setError(normalizeCommandError(cause))
    }
  }

  const openExternalPath = async (remotePath: string) => {
    try {
      const watch = await openRemoteInExternalEditor(session.id, remotePath)
      setWatches((current) => [watch, ...current.filter((item) => item.watchId !== watch.watchId)])
      showNotice(`已用外部编辑器打开 ${remotePath.split('/').pop() ?? remotePath}`)
    } catch (cause) {
      setError(normalizeCommandError(cause))
    }
  }

  const copyPaths = async () => {
    const text = selected.length > 0 ? selected.map((entry) => entry.path).join('\n') : (listing?.path ?? '')
    if (!text) return
    await navigator.clipboard.writeText(text)
    showNotice(selected.length > 1 ? `已复制 ${selected.length} 条远端路径` : `已复制路径 ${text}`)
  }

  const addBookmark = async (event: FormEvent) => {
    event.preventDefault()
    if (!listing?.path) return
    try {
      const label = bookmarkLabel.trim() || listing.path.split('/').filter(Boolean).pop() || '/'
      const saved = await saveSftpBookmark({
        label,
        path: listing.path,
        connectionId: bookmarkScoped ? connectionId : undefined,
      })
      setBookmarks((current) => [saved, ...current.filter((item) => item.id !== saved.id)])
      setBookmarkLabel('')
      showNotice(`已收藏路径 ${saved.label}`)
    } catch (cause) {
      setError(normalizeCommandError(cause))
    }
  }

  const removeBookmark = async (bookmarkId: string) => {
    try {
      await deleteSftpBookmark(bookmarkId)
      setBookmarks((current) => current.filter((item) => item.id !== bookmarkId))
    } catch (cause) {
      setError(normalizeCommandError(cause))
    }
  }

  const handleConflictDecision = async (action: TransferConflictAction) => {
    if (!currentConflict || resolvingConflict) return
    setResolvingConflict(true)
    try {
      await respondTransferConflict({
        promptId: currentConflict.promptId,
        taskId: currentConflict.taskId,
        action,
        applyToAll: applyConflictToAll,
      })
      setConflictQueue((queue) => queue.slice(1))
      setApplyConflictToAll(false)
    } catch (cause) {
      setError(normalizeCommandError(cause))
      setConflictQueue((queue) => queue.slice(1))
    } finally {
      setResolvingConflict(false)
    }
  }

  const handleConcurrencyChange = async (nextLimit: number) => {
    setConcurrency(nextLimit)
    try {
      await setTransferConcurrency(nextLimit)
    } catch (cause) {
      setError(normalizeCommandError(cause))
    }
  }

  const commitTaskSpeed = async (taskId: string) => {
    const raw = taskSpeedDrafts[taskId]
    if (raw === undefined) return
    const kbps = Math.max(0, Math.min(1_000_000, Math.round(Number(raw) || 0)))
    setTaskSpeedDrafts((current) => {
      const next = { ...current }
      delete next[taskId]
      return next
    })
    try {
      await setTransferBandwidthLimit(session.id, taskId, kbps)
    } catch (cause) {
      setError(normalizeCommandError(cause))
    }
  }

  const handleWatchResolution = async (watchId: string, action: RemoteWatchConflictAction) => {
    try {
      const updated = await resolveRemoteWatchConflict(watchId, action)
      setWatches((current) => [updated, ...current.filter((item) => item.watchId !== updated.watchId)])
    } catch (cause) {
      setError(normalizeCommandError(cause))
    }
  }

  const remoteBrowserBody = (
    <>
      <form className="sftp-pathbar" onSubmit={submitPath}>
        <button type="button" disabled={!listing?.parentPath || loading} onClick={() => void browse(listing?.parentPath)} aria-label="上级目录">↑</button>
        <input value={path} onChange={(event) => setPath(event.target.value)} placeholder="远端路径" aria-label="远端路径" />
        <button type="button" disabled={!listing?.path} onClick={() => void copyPaths()} aria-label="复制路径" title="复制当前或选中路径">⎘</button>
        <button type="button" disabled={loading} onClick={() => void browse(listing?.path)} aria-label="刷新">↻</button>
      </form>
      <div className="sftp-filter-bar">
        <input
          value={filterQuery}
          onChange={(event) => setFilterQuery(event.target.value)}
          placeholder="过滤远端文件名…"
          aria-label="过滤远端文件"
        />
        <select value={sortKey} onChange={(event) => setSortKey(event.target.value as SftpSortKey)} aria-label="排序字段">
          <option value="name">名称</option>
          <option value="size">大小</option>
          <option value="modifiedAt">修改时间</option>
          <option value="permissions">权限</option>
        </select>
        <button
          type="button"
          onClick={() => setSortDirection((current) => (current === 'asc' ? 'desc' : 'asc'))}
          title={sortDirection === 'asc' ? '升序（点击切换降序）' : '降序（点击切换升序）'}
          aria-label="切换排序方向"
        >
          {sortDirection === 'asc' ? '↑' : '↓'}
        </button>
      </div>
      <div className="sftp-actions">
        <button type="button" disabled={!listing || loading} onClick={() => void uploadFiles()}>上传文件</button>
        <button type="button" disabled={!listing || loading} onClick={() => void uploadDirectory()}>上传目录</button>
        <button type="button" disabled={selected.length === 0 || loading} onClick={() => void download()}>下载到</button>
        <button type="button" disabled={!listing || loading} onClick={() => openDialog('create')}>新建</button>
        <button type="button" disabled={!listing || loading} onClick={() => openDialog('symlink')}>软链接</button>
        <button type="button" disabled={selected.length !== 1 || loading} onClick={() => openDialog('rename')}>重命名</button>
        <button type="button" disabled={selected.length !== 1 || selected[0]?.kind !== 'file' || loading} onClick={() => void editSelected()}>编辑文本</button>
        <button type="button" disabled={selected.length !== 1 || selected[0]?.kind !== 'file' || loading} onClick={() => selected[0] && void openExternalPath(selected[0].path)}>外部编辑</button>
        <button type="button" disabled={selected.length === 0 || loading} onClick={() => openDialog('permissions')}>权限</button>
        <button type="button" disabled={selected.length === 0 || loading} onClick={() => openDialog('ownership')}>属主</button>
        <button className="danger" type="button" disabled={selected.length === 0 || loading} onClick={() => openDialog('delete')}>删除</button>
      </div>
      <div className="sftp-selection-bar">
        <label>
          冲突
          <select value={conflictPolicy} onChange={(event) => setConflictPolicy(event.target.value as TransferConflictPolicy)}>
            <option value="ask">遇到时询问</option>
            <option value="overwrite">覆盖</option>
            <option value="skip">跳过</option>
            <option value="rename">自动重命名</option>
          </select>
        </label>
        <button type="button" disabled={!visibleEntries.length} onClick={() => setSelectedPaths(new Set(visibleEntries.map((entry) => entry.path)))}>
          全选 ({visibleEntries.length})
        </button>
        <span>已选 {selected.length}</span>
      </div>
      {loading && !listing ? <div className="sftp-loading">正在建立 SFTP 通道…</div> : viewMode === 'tree' ? (
        <div className="sftp-tree" role="tree" aria-label="远端文件树">
          {treeRootPath && treeListings.get(treeRootPath) ? <TreeDirectory
            listing={treeListings.get(treeRootPath)!}
            depth={0}
            filterQuery={filterQuery}
            sortKey={sortKey}
            sortDirection={sortDirection}
            expandedPaths={expandedPaths}
            loadingPaths={treeLoadingPaths}
            listings={treeListings}
            selectedPaths={selectedPaths}
            onToggle={(entry) => void toggleTreeDirectory(entry)}
            onFocusDirectory={(entry) => void focusTreeDirectory(entry)}
            onSelect={chooseTreeEntry}
            onDragStartEntry={startRemoteDrag}
            onDragEndEntry={endInternalDrag}
            onLoadMore={(target, cursor) => void loadTreeDirectory(target, cursor)}
          /> : <div className="sftp-empty">此目录为空</div>}
        </div>
      ) : (
        <div className="sftp-list" role="listbox" aria-multiselectable="true">
          {visibleEntries.map((entry, index) => (
            <button
              className="sftp-entry"
              type="button"
              role="option"
              draggable
              aria-selected={selectedPaths.has(entry.path)}
              key={entry.path}
              data-selected={selectedPaths.has(entry.path)}
              onClick={(event) => chooseEntry(event, entry, index)}
              onDoubleClick={() => {
                if (entry.kind === 'directory') void browse(entry.path)
                else if (entry.kind === 'file') void readRemoteText(session.id, entry.path).then(setEditor).catch((cause) => setError(normalizeCommandError(cause)))
              }}
              onDragStart={(event) => startRemoteDrag(event, entry)}
              onDragEnd={endInternalDrag}
              title={entry.kind === 'symlink' ? `链接到 ${entry.symlinkTarget ?? '未知目标'}` : entry.path}
            >
              <Icon name={entry.kind === 'directory' ? 'folder' : 'terminal'} />
              <span className="sftp-entry-main">
                <strong>{entry.name}</strong>
                <small>{entry.permissions} · {entry.permissionMode?.toString(8).padStart(3, '0') ?? '---'} · {entry.uid ?? '—'}:{entry.gid ?? '—'}</small>
              </span>
              <span className="sftp-entry-meta">
                <span>{entry.kind === 'directory' ? '目录' : entry.kind === 'symlink' ? '链接' : formatSize(entry.size)}</span>
                <small>{entry.modifiedAt ? new Date(entry.modifiedAt).toLocaleString() : '—'}</small>
              </span>
            </button>
          ))}
          {listing && visibleEntries.length === 0 && <div className="sftp-empty">{filterQuery ? '没有匹配的远端项目' : '此目录为空'}</div>}
          {listing?.nextCursor && <button className="sftp-load-more" type="button" disabled={loading} onClick={() => void browse(listing.path, listing.nextCursor)}>加载更多</button>}
        </div>
      )}
      {listing?.truncated && <footer className="sftp-notice">大目录已渐进加载，每次最多 1000 项</footer>}
    </>
  )

  return (
    <aside
      ref={panelRef}
      className={viewMode === 'dual' ? 'sftp-panel dual' : 'sftp-panel'}
      hidden={!visible}
      aria-label={`${session.title} 文件浏览器`}
    >
      <header className="sftp-header">
        <div>
          <Icon name="folder" />
          <strong>文件浏览器</strong>
          <span>SFTP</span>
        </div>
        <div className="sftp-header-tools">
          <button
            type="button"
            className={followCwd ? 'sftp-tool-pill active' : 'sftp-tool-pill'}
            aria-pressed={followCwd}
            onClick={() => setFollowCwd((value) => !value)}
            title={terminalCwd ? `跟随终端当前目录 (${terminalCwd})` : '跟随终端目录 (需远端 Shell 输出 OSC 7)'}
          >
            跟随终端
          </button>
          <button
            type="button"
            className={bookmarksOpen ? 'sftp-tool-pill active' : 'sftp-tool-pill'}
            aria-pressed={bookmarksOpen}
            onClick={() => setBookmarksOpen((value) => !value)}
            title="常用路径书签"
          >
            书签 ({bookmarks.length})
          </button>
          <div className="sftp-view-switch" aria-label="文件显示模式">
            <button className={viewMode === 'tree' ? 'active' : ''} type="button" aria-pressed={viewMode === 'tree'} onClick={() => setViewMode('tree')}>文件树</button>
            <button className={viewMode === 'directory' ? 'active' : ''} type="button" aria-pressed={viewMode === 'directory'} onClick={() => setViewMode('directory')}>目录</button>
            <button className={viewMode === 'dual' ? 'active' : ''} type="button" aria-pressed={viewMode === 'dual'} onClick={() => setViewMode('dual')}>双栏</button>
          </div>
          <button type="button" onClick={onClose} aria-label="关闭文件面板"><Icon name="close" /></button>
        </div>
      </header>

      {bookmarksOpen && (
        <div className="sftp-bookmarks-drawer" role="region" aria-label="SFTP 路径书签">
          <form onSubmit={addBookmark}>
            <input
              value={bookmarkLabel}
              onChange={(event) => setBookmarkLabel(event.target.value)}
              placeholder={listing?.path ? `收藏当前: ${listing.path}` : '书签名称'}
              maxLength={64}
            />
            {connectionId && (
              <label>
                <input type="checkbox" checked={bookmarkScoped} onChange={(event) => setBookmarkScoped(event.target.checked)} />
                仅此主机
              </label>
            )}
            <button type="submit" disabled={!listing?.path}>添加</button>
          </form>
          <div className="sftp-bookmarks-list">
            {bookmarks.length === 0 ? <span className="sftp-bookmarks-empty">暂无书签，可随时收藏当前远端目录</span> : bookmarks.map((item) => (
              <div key={item.id} className="sftp-bookmark-chip">
                <button type="button" onClick={() => { void browse(item.path, undefined, viewMode === 'tree'); setBookmarksOpen(false) }} title={item.path}>
                  <strong>{item.label}</strong>
                  <small>{item.path}</small>
                </button>
                <button type="button" aria-label={`删除书签 ${item.label}`} onClick={() => void removeBookmark(item.id)}>×</button>
              </div>
            ))}
          </div>
        </div>
      )}

      {notice && <div className="sftp-inline-notice" role="status">{notice}</div>}
      {error && <div className="sftp-error" role="alert"><ErrorDetails error={error} /><button type="button" onClick={() => setError(undefined)}>关闭</button></div>}

      {watches.length > 0 && (
        <div className="sftp-watches-bar" role="region" aria-label="外部编辑器监听">
          {watches.map((watch) => (
            <div key={watch.watchId} className={`sftp-watch-item status-${watch.status}`}>
              <div>
                <strong title={watch.remotePath}>{watch.remotePath.split('/').pop() ?? watch.remotePath}</strong>
                <span>{{
                  watching: '监听中',
                  syncing: '同步中',
                  synced: '已同步',
                  conflict: '远端冲突',
                  error: '同步错误',
                  closed: '已关闭',
                }[watch.status]}</span>
              </div>
              {watch.message && <small>{watch.message}</small>}
              <div className="sftp-watch-actions">
                {watch.status === 'conflict' && (
                  <>
                    <button type="button" className="danger" onClick={() => void handleWatchResolution(watch.watchId, 'overwrite')}>覆盖远端</button>
                    <button type="button" onClick={() => void handleWatchResolution(watch.watchId, 'reload')}>拉取远端</button>
                  </>
                )}
                <button type="button" onClick={() => void closeRemoteWatch(watch.watchId)}>停止监听</button>
              </div>
            </div>
          ))}
        </div>
      )}

      <div className={viewMode === 'dual' ? 'sftp-panes-split' : 'sftp-pane-single'}>
        {viewMode === 'dual' && (
          <section
            className={localDragOver ? 'sftp-local-pane drag-over' : 'sftp-local-pane'}
            aria-label="本地文件系统"
            onDragOver={(event) => {
              if (internalDragRef.current?.kind === 'remote') {
                event.preventDefault()
                setLocalDragOver(true)
              }
            }}
            onDragLeave={() => setLocalDragOver(false)}
            onDrop={dropOnLocal}
          >
            <div className="sftp-subpane-title">
              <strong>本地目录</strong>
              <div>
                <button
                  type="button"
                  disabled={!localListing?.path || localSelectedPaths.size === 0 || !listing}
                  onClick={() => void enqueueUpload([...localSelectedPaths])}
                  title="上传选中本地文件/目录到右侧远端目录"
                >
                  上传 →
                </button>
                <button type="button" disabled={!localListing?.path} onClick={() => openDialog('createLocal')}>新建</button>
              </div>
            </div>
            <form className="sftp-pathbar" onSubmit={submitLocalPath}>
              <button
                type="button"
                disabled={localListing?.parentPath === undefined || localLoading}
                onClick={() => void browseLocal(localListing?.parentPath)}
                aria-label="本地上级目录"
              >
                ↑
              </button>
              <input
                value={localPathInput}
                onChange={(event) => setLocalPathInput(event.target.value)}
                placeholder="本地路径（留空列出驱动器）"
                aria-label="本地路径"
              />
              <button type="button" disabled={localLoading} onClick={() => void browseLocal(localListing?.path)} aria-label="刷新本地">↻</button>
            </form>
            <div className="sftp-filter-bar">
              <input
                value={localFilterQuery}
                onChange={(event) => setLocalFilterQuery(event.target.value)}
                placeholder="过滤本地文件…"
                aria-label="过滤本地文件"
              />
            </div>
            <div className="sftp-list" role="listbox" aria-multiselectable="true" aria-label="本地文件列表">
              {visibleLocalEntries.map((entry) => (
                <button
                  key={entry.path}
                  type="button"
                  role="option"
                  draggable={Boolean(localListing?.path)}
                  className="sftp-entry"
                  aria-selected={localSelectedPaths.has(entry.path)}
                  data-selected={localSelectedPaths.has(entry.path)}
                  onClick={(event) => chooseLocalEntry(event, entry)}
                  onDoubleClick={() => entry.kind === 'directory' && void browseLocal(entry.path)}
                  onDragStart={(event) => startLocalDrag(event, entry)}
                  onDragEnd={endInternalDrag}
                  title={entry.path}
                >
                  <Icon name={entry.kind === 'directory' ? 'folder' : 'terminal'} />
                  <span className="sftp-entry-main">
                    <strong>{entry.name}</strong>
                    <small>{entry.kind === 'directory' ? '本地目录' : entry.kind === 'symlink' ? '链接' : formatSize(entry.size)}</small>
                  </span>
                  <span className="sftp-entry-meta">
                    <small>{entry.modifiedAt ? new Date(entry.modifiedAt).toLocaleDateString() : '—'}</small>
                  </span>
                </button>
              ))}
              {localListing && visibleLocalEntries.length === 0 && <div className="sftp-empty">本地目录为空</div>}
            </div>
            {localDragOver && <div className="sftp-pane-drop-hint">释放以下载到 {localListing?.path}</div>}
          </section>
        )}

        <section
          className="sftp-remote-pane"
          aria-label="远端文件系统"
          onDragOver={(event) => {
            event.preventDefault()
            setDragging(true)
          }}
          onDragLeave={() => setDragging(false)}
          onDrop={dropOnRemote}
        >
          {viewMode === 'dual' && (
            <div className="sftp-subpane-title">
              <strong>远端目录</strong>
              <span>{listing?.path ?? '/'}</span>
            </div>
          )}
          {remoteBrowserBody}
          {dragging && <div className="sftp-drop-target">释放到 <strong>{listing?.path}</strong>，将按队列策略上传</div>}
        </section>
      </div>

      {viewMode !== 'dual' && draggingRemoteQuickDrop && defaultDownloadDirectory && (
        <div
          className="sftp-quick-download-drop"
          onDragOver={(event) => event.preventDefault()}
          onDrop={quickDropDownload}
        >
          释放到此处快速下载至默认目录：{defaultDownloadDirectory}
        </div>
      )}

      {tasks.length > 0 && (
        <section className="transfer-tasks" aria-label="传输中心">
          <header>
            <strong>传输中心</strong>
            <span>{activeCount} 个活动</span>
            <div className="transfer-header-controls">
              <label title="全局并发传输数">
                并发
                <select
                  value={concurrency}
                  onChange={(event) => void handleConcurrencyChange(Number(event.target.value))}
                  aria-label="并发传输上限"
                >
                  {[1, 2, 3, 4, 5, 6, 7, 8].map((n) => <option key={n} value={n}>{n}</option>)}
                </select>
              </label>
              {runningCount > 0 && <button type="button" onClick={() => void pauseAllTransfers(session.id)}>全部暂停</button>}
              {pausedCount > 0 && <button type="button" onClick={() => void resumeAllTransfers(session.id)}>全部继续</button>}
              <button type="button" onClick={() => void clearFinished()}>清理完成项</button>
            </div>
          </header>
          {tasks.map((task) => {
            const percent = task.totalBytes ? Math.min(100, (task.transferredBytes / task.totalBytes) * 100) : 0
            const isActive = ACTIVE_TRANSFER_STATUSES.has(task.status)
            const speedDraft = taskSpeedDrafts[task.id] ?? String(task.bandwidthLimitKbps ?? 0)
            return (
              <div className="transfer-task" key={task.id}>
                <div>
                  <strong>{task.direction === 'upload' ? '↑' : '↓'} {task.fileName}</strong>
                  <span className={`transfer-status-${task.status}`}>
                    {{
                      queued: '排队',
                      scanning: '扫描',
                      running: '传输',
                      paused: '已暂停',
                      'waiting-conflict': '等待冲突确认',
                      completed: '完成',
                      failed: '失败',
                      cancelled: '取消',
                    }[task.status]}
                  </span>
                </div>
                <progress value={percent} max="100" />
                <small>{task.completedFiles}/{task.totalFiles} 文件 · {task.completedDirectories}/{task.totalDirectories} 目录 · 跳过 {task.skippedFiles}</small>
                <small>{formatSize(task.transferredBytes)} / {task.totalBytes === undefined ? '未知' : formatSize(task.totalBytes)} · {formatSize(task.bytesPerSecond)}/s · {task.elapsedSeconds}s</small>
                {task.currentPath && <small className="transfer-current">{task.currentPath}</small>}
                {task.error && <small className="transfer-error">{task.error}{task.errors.length ? ` · ${task.errors.slice(0, 3).join('；')}` : ''}</small>}
                <div className="transfer-task-controls">
                  {isActive && (
                    <label className="transfer-speed-limit">
                      限速(KB/s)
                      <input
                        type="number"
                        min={0}
                        max={1000000}
                        value={speedDraft}
                        onChange={(event) => setTaskSpeedDrafts((current) => ({ ...current, [task.id]: event.target.value }))}
                        onBlur={() => void commitTaskSpeed(task.id)}
                        onKeyDown={(event) => {
                          if (event.key === 'Enter') {
                            event.preventDefault()
                            void commitTaskSpeed(task.id)
                          }
                        }}
                        title="0 表示不限速，回车或失焦生效"
                      />
                    </label>
                  )}
                  {['queued', 'scanning', 'running'].includes(task.status) && (
                    <button type="button" onClick={() => void pauseTransfer(session.id, task.id)}>暂停</button>
                  )}
                  {task.status === 'paused' && (
                    <button type="button" onClick={() => void resumeTransfer(session.id, task.id)}>继续</button>
                  )}
                  {isActive && (
                    <button type="button" onClick={() => void cancelTransfer(session.id, task.id)}>取消</button>
                  )}
                  {['failed', 'cancelled'].includes(task.status) && (
                    <button type="button" onClick={() => void retry(task)}>重试</button>
                  )}
                </div>
              </div>
            )
          })}
        </section>
      )}

      {currentConflict && (
        <div className="sftp-dialog-backdrop" role="presentation">
          <div className="sftp-dialog sftp-conflict-dialog" role="alertdialog" aria-modal="true" aria-labelledby="sftp-conflict-title">
            <span className="eyebrow">TRANSFER CONFLICT</span>
            <h2 id="sftp-conflict-title">目标文件已存在，请选择处理方式</h2>
            <p>
              <strong>来源：</strong>{currentConflict.sourcePath} ({currentConflict.sourceSize !== undefined ? formatSize(currentConflict.sourceSize) : '未知'})<br />
              <strong>目标：</strong>{currentConflict.targetPath} ({currentConflict.targetSize !== undefined ? formatSize(currentConflict.targetSize) : '未知'})
            </p>
            <label className="sftp-check">
              <input
                type="checkbox"
                checked={applyConflictToAll}
                onChange={(event) => setApplyConflictToAll(event.target.checked)}
              />
              应用到本次任务其余冲突文件
            </label>
            <div className="sftp-conflict-actions">
              <button type="button" disabled={resolvingConflict} onClick={() => void handleConflictDecision('cancel')}>取消传输</button>
              <button type="button" disabled={resolvingConflict} onClick={() => void handleConflictDecision('skip')}>跳过</button>
              <button type="button" className="danger" disabled={resolvingConflict} onClick={() => void handleConflictDecision('overwrite')}>覆盖</button>
              <button type="button" className="confirm" disabled={resolvingConflict} onClick={() => void handleConflictDecision('rename')}>自动重命名</button>
            </div>
          </div>
        </div>
      )}

      {dialog && (
        <div className="sftp-dialog-backdrop" role="presentation">
          <form className="sftp-dialog" role="dialog" aria-modal="true" aria-labelledby="sftp-dialog-title" onSubmit={submitOperation}>
            <span className="eyebrow">{dialog === 'createLocal' ? 'LOCAL OPERATION' : 'REMOTE OPERATION'}</span>
            <h2 id="sftp-dialog-title">{{
              create: '新建远端文件夹',
              createLocal: '新建本地文件夹',
              rename: '重命名',
              delete: '删除确认',
              permissions: '修改 Unix 权限',
              symlink: '创建远端软链接',
              ownership: '修改文件属主 (chown)',
            }[dialog]}</h2>
            {dialog === 'delete' && (
              <p>将删除 {selected.length} 个对象（含 {selected.filter((entry) => entry.kind === 'directory').length} 个目录）。远端删除不可恢复，操作严格限制在所选根路径内且不会跟随软链接。</p>
            )}
            {(dialog === 'create' || dialog === 'createLocal' || dialog === 'rename') && (
              <label>名称<input autoFocus value={name} onChange={(event) => setName(event.target.value)} maxLength={255} /></label>
            )}
            {dialog === 'symlink' && (
              <>
                <label>软链接名称<input autoFocus value={name} onChange={(event) => setName(event.target.value)} maxLength={255} placeholder="例如 current.conf" /></label>
                <label>目标路径<input value={symlinkTarget} onChange={(event) => setSymlinkTarget(event.target.value)} maxLength={4096} placeholder="例如 /etc/nginx/sites-available/app.conf" /></label>
              </>
            )}
            {dialog === 'ownership' && (
              <>
                <label>UID（留空保持不变）<input type="number" min={0} value={chownUid} onChange={(event) => setChownUid(event.target.value)} placeholder="例如 1000" /></label>
                <label>GID（留空保持不变）<input type="number" min={0} value={chownGid} onChange={(event) => setChownGid(event.target.value)} placeholder="例如 1000" /></label>
              </>
            )}
            {dialog === 'permissions' && <PermissionEditor mode={mode} onChange={setMode} />}
            {(dialog === 'delete' || dialog === 'permissions' || dialog === 'ownership') && selected.some((entry) => entry.kind === 'directory') && (
              <label className="sftp-check"><input type="checkbox" checked={recursive} onChange={(event) => setRecursive(event.target.checked)} />递归处理目录内容</label>
            )}
            <div>
              <button type="button" disabled={mutating} onClick={() => setDialog(undefined)}>取消</button>
              <button
                className={dialog === 'delete' ? 'danger' : 'confirm'}
                type="submit"
                disabled={
                  mutating
                  || ((dialog === 'create' || dialog === 'createLocal' || dialog === 'rename') && !name.trim())
                  || (dialog === 'symlink' && (!name.trim() || !symlinkTarget.trim()))
                  || (dialog === 'ownership' && !chownUid.trim() && !chownGid.trim())
                }
              >
                {mutating ? '处理中…' : dialog === 'delete' ? '确认删除' : '确认'}
              </button>
            </div>
          </form>
        </div>
      )}

      {editor && (
        <Suspense fallback={<div className="remote-editor-backdrop" role="presentation" />}>
          <RemoteCodeEditor
            sessionId={session.id}
            file={editor}
            onChange={setEditor}
            onClose={() => setEditor(undefined)}
            onOpenExternal={openExternalPath}
            onError={(cause) => setError(normalizeCommandError(cause))}
          />
        </Suspense>
      )}
    </aside>
  )
}

interface TreeDirectoryProps {
  listing: RemoteDirectoryListing
  depth: number
  filterQuery: string
  sortKey: SftpSortKey
  sortDirection: SftpSortDirection
  expandedPaths: Set<string>
  loadingPaths: Set<string>
  listings: Map<string, RemoteDirectoryListing>
  selectedPaths: Set<string>
  onToggle: (entry: RemoteDirectoryEntry) => void
  onFocusDirectory: (entry: RemoteDirectoryEntry) => void
  onSelect: (event: MouseEvent, entry: RemoteDirectoryEntry, parent: RemoteDirectoryListing) => void
  onDragStartEntry: (event: DragEvent, entry: RemoteDirectoryEntry) => void
  onDragEndEntry: () => void
  onLoadMore: (path: string, cursor: string) => void
}

function TreeDirectory(props: TreeDirectoryProps) {
  const entries = filterAndSortRemoteEntries(
    props.listing.entries,
    props.filterQuery,
    props.sortKey,
    props.sortDirection,
  )
  return (
    <div role={props.depth === 0 ? 'group' : undefined}>
      {props.depth === 0 && (
        <div className="sftp-tree-root" title={props.listing.path}>
          <Icon name="folder" />
          <span>{props.listing.path}</span>
        </div>
      )}
      {entries.map((entry) => {
        const directory = entry.kind === 'directory'
        const expanded = directory && props.expandedPaths.has(entry.path)
        const child = directory ? props.listings.get(entry.path) : undefined
        return (
          <div key={entry.path} role="treeitem" aria-expanded={directory ? expanded : undefined}>
            <div className="sftp-tree-row" data-selected={props.selectedPaths.has(entry.path)} style={{ paddingLeft: `${8 + props.depth * 15}px` }}>
              {directory ? (
                <button
                  className="sftp-tree-toggle"
                  type="button"
                  aria-label={expanded ? `折叠 ${entry.name}` : `展开 ${entry.name}`}
                  onClick={() => props.onToggle(entry)}
                >
                  {props.loadingPaths.has(entry.path) ? '…' : expanded ? '⌄' : '›'}
                </button>
              ) : (
                <span className="sftp-tree-spacer" />
              )}
              <button
                className="sftp-tree-entry"
                type="button"
                draggable
                onClick={(event) => props.onSelect(event, entry, props.listing)}
                onDoubleClick={() => directory && props.onFocusDirectory(entry)}
                onDragStart={(event) => props.onDragStartEntry(event, entry)}
                onDragEnd={props.onDragEndEntry}
                title={entry.kind === 'symlink' ? `${entry.path} → ${entry.symlinkTarget ?? '未知'}` : entry.path}
              >
                <Icon name={directory ? 'folder' : 'terminal'} />
                <span>{entry.name}</span>
                {!directory && <small>{formatSize(entry.size)}</small>}
              </button>
            </div>
            {expanded && child && <TreeDirectory {...props} listing={child} depth={props.depth + 1} />}
          </div>
        )
      })}
      {props.listing.nextCursor && (
        <button
          className="sftp-tree-load-more"
          type="button"
          disabled={props.loadingPaths.has(props.listing.path)}
          onClick={() => props.onLoadMore(props.listing.path, props.listing.nextCursor!)}
        >
          加载更多
        </button>
      )}
      {entries.length === 0 && (
        <div className="sftp-tree-empty" style={{ paddingLeft: `${28 + props.depth * 15}px` }}>
          {props.filterQuery ? '无匹配项' : '空目录'}
        </div>
      )}
    </div>
  )
}

function PermissionEditor({ mode, onChange }: { mode: number; onChange: (mode: number) => void }) {
  const permissions = [
    ['所有者读', 0o400], ['所有者写', 0o200], ['所有者执行', 0o100],
    ['用户组读', 0o040], ['用户组写', 0o020], ['用户组执行', 0o010],
    ['其他人读', 0o004], ['其他人写', 0o002], ['其他人执行', 0o001],
  ] as const
  return (
    <fieldset className="permission-editor">
      <legend>权限模式 {mode.toString(8).padStart(3, '0')}</legend>
      {permissions.map(([label, bit]) => (
        <label key={bit}>
          <input
            type="checkbox"
            checked={(mode & bit) !== 0}
            onChange={(event) => onChange(event.target.checked ? mode | bit : mode & ~bit)}
          />
          {label}
        </label>
      ))}
    </fieldset>
  )
}
