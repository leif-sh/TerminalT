export type RemoteEntryKind = 'directory' | 'file' | 'symlink' | 'other'

export interface RemoteDirectoryEntry {
  name: string
  path: string
  kind: RemoteEntryKind
  size: number
  modifiedAt?: string
  permissions: string
  permissionMode?: number
  uid?: number
  gid?: number
  symlinkTarget?: string
}

export interface RemoteDirectoryListing {
  path: string
  parentPath?: string
  entries: RemoteDirectoryEntry[]
  truncated: boolean
  nextCursor?: string
}

export type TransferDirection = 'upload' | 'download'
export type TransferConflictPolicy = 'ask' | 'overwrite' | 'skip' | 'rename'
export type TransferStatus =
  | 'queued'
  | 'scanning'
  | 'running'
  | 'paused'
  | 'waiting-conflict'
  | 'completed'
  | 'failed'
  | 'cancelled'

export interface TransferTask {
  id: string
  createdAt: string
  sessionId: string
  fileName: string
  direction: TransferDirection
  source: string
  target: string
  sources: string[]
  targetDirectory: string
  conflictPolicy: TransferConflictPolicy
  transferredBytes: number
  totalBytes?: number
  totalFiles: number
  totalDirectories: number
  completedFiles: number
  completedDirectories: number
  skippedFiles: number
  bytesPerSecond: number
  currentPath?: string
  elapsedSeconds: number
  bandwidthLimitKbps: number
  resumable: boolean
  status: TransferStatus
  error?: string
  errors: string[]
}

export interface TransferProgressPayload { task: TransferTask }

export type TransferConflictAction = 'overwrite' | 'skip' | 'rename' | 'cancel'

export interface TransferConflictPromptPayload {
  promptId: string
  sessionId: string
  taskId: string
  direction: TransferDirection
  sourcePath: string
  targetPath: string
  sourceSize?: number
  targetSize?: number
  sourceModifiedAt?: string
  targetModifiedAt?: string
}

export interface TransferConflictResponse {
  promptId: string
  taskId: string
  action: TransferConflictAction
  applyToAll: boolean
}

export type LocalEntryKind = 'directory' | 'file' | 'symlink' | 'other'

export interface LocalDirectoryEntry {
  name: string
  path: string
  kind: LocalEntryKind
  size: number
  modifiedAt?: string
}

export interface LocalDirectoryListing {
  path: string
  parentPath?: string
  entries: LocalDirectoryEntry[]
  truncated: boolean
}

export interface SftpBookmark {
  id: string
  label: string
  path: string
  connectionId?: string
  createdAt: string
}

export interface SaveSftpBookmarkRequest {
  id?: string
  label: string
  path: string
  connectionId?: string
}

export type RemoteWatchStatus = 'watching' | 'syncing' | 'synced' | 'conflict' | 'error' | 'closed'

export interface RemoteWatchEntry {
  watchId: string
  sessionId: string
  remotePath: string
  localPath: string
  status: RemoteWatchStatus
  lastSyncedAt?: string
  errorCode?: string
  message?: string
}

export interface RemoteWatchStatusPayload {
  entry: RemoteWatchEntry
}

export type RemoteWatchConflictAction = 'overwrite' | 'reload'

export type SftpSortKey = 'name' | 'size' | 'modifiedAt' | 'permissions'
export type SftpSortDirection = 'asc' | 'desc'
