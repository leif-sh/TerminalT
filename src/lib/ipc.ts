import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type {
  SessionBackendKind,
  SessionOutputPayload,
  SessionState,
  SessionStatus,
  SessionStatusPayload,
  TerminalSize,
} from '../domain/session/types'
import { getCurrentLocale, localizeErrorMessage } from './i18n'
import type {
  AgentIdentityInfo,
  AssetTransferSummary,
  AuthenticationPromptPayload,
  AuthenticationPromptResponse,
  CommitSshConfigImportRequest,
  ConnectionAssetSnapshot,
  ConnectionGroup,
  ConnectionProfile,
  ConnectionProgressPayload,
  ConnectionRequest,
  ConnectionTestResult,
  DeployPublicKeyRequest,
  DeployPublicKeyResult,
  GenerateSshKeyRequest,
  GeneratedSshKeyInfo,
  HostKeyApproval,
  HostKeyInspection,
  IdentityProfile,
  SaveConnectionRequest,
  SaveIdentityRequest,
  SshConfigImportPreview,
  SshConfigImportResult,
  StoredHostKeyRecord,
} from '../domain/connection/types'
import type { TerminalSettings } from '../domain/terminal/settings'
import type { WorkspaceSnapshot } from '../domain/workspace/types'
import type {
  BatchExecRequest,
  BatchExecResult,
  CastRecordingData,
  ProcessSignal,
  QuickCommandSnapshot,
  QuickCommandTransferSummary,
  RemoteProcessList,
  RemoteTextFile,
  ScrollbackExportSummary,
  ServerMetricsSnapshot,
  SessionLogFormat,
  SessionLogStatus,
  StartSessionLogRequest,
} from '../domain/operations/types'
import type {
  LocalDirectoryListing,
  RemoteDirectoryListing,
  RemoteWatchConflictAction,
  RemoteWatchEntry,
  RemoteWatchStatusPayload,
  SaveSftpBookmarkRequest,
  SftpBookmark,
  TransferConflictPolicy,
  TransferConflictPromptPayload,
  TransferConflictResponse,
  TransferDirection,
  TransferProgressPayload,
  TransferTask,
} from '../domain/sftp/types'
import type { SaveTunnelRequest, TunnelProfile, TunnelRuntimeState, TunnelStatusPayload } from '../domain/tunnel/types'
import type {
  DetectedLocalShell,
  LocalProfileSnapshot,
  LocalTerminalProfile,
  SaveLocalProfileRequest,
  StartLocalSessionRequest,
} from '../domain/local/types'
import type {
  SaveSerialProfileRequest,
  SerialPortInfo,
  SerialProfile,
  SerialProfileSnapshot,
  StartSerialSessionRequest,
} from '../domain/serial/types'
import type {
  ContainerDiscoveryResult,
  StartContainerSessionRequest,
} from '../domain/containers/types'

export interface HealthResponse {
  status: 'ok'
  protocolVersion: number
  appVersion: string
}

export interface AppCommandError {
  code: string
  category: string
  message: string
  technicalDetails?: string
  retryable: boolean
}

export interface KeepaliveOptions {
  enabled: boolean
  seconds: number
}

export interface WorkspaceLoadResult {
  snapshot: WorkspaceSnapshot
  warningCode?: 'WORKSPACE-SCHEMA-INVALID'
}

type OutputHandler = (payload: SessionOutputPayload) => void
type StatusHandler = (payload: SessionStatusPayload) => void
type ProgressHandler = (payload: ConnectionProgressPayload) => void
type TransferHandler = (payload: TransferProgressPayload) => void
type TransferConflictHandler = (payload: TransferConflictPromptPayload) => void
type RemoteWatchHandler = (payload: RemoteWatchStatusPayload) => void
type AuthenticationPromptHandler = (payload: AuthenticationPromptPayload) => void

const browserOutputHandlers = new Set<OutputHandler>()
const browserStatusHandlers = new Set<StatusHandler>()
const browserProgressHandlers = new Set<ProgressHandler>()
const browserTunnelHandlers = new Set<(payload: TunnelStatusPayload) => void>()
const previewAssetsKey = 'terminalt-preview-assets-v1'

function emptyPreviewAssets(): ConnectionAssetSnapshot {
  const now = new Date().toISOString()
  return { schemaVersion: 4, defaultGroupId: 'default', groups: [{ id: 'default', name: '默认分组', createdAt: now, updatedAt: now }], connections: [], recentTargets: [], tunnels: [], identities: [] }
}

function readPreviewAssets(): ConnectionAssetSnapshot {
  const stored = localStorage.getItem(previewAssetsKey)
  return stored ? JSON.parse(stored) as ConnectionAssetSnapshot : emptyPreviewAssets()
}

function writePreviewAssets(snapshot: ConnectionAssetSnapshot): void {
  localStorage.setItem(previewAssetsKey, JSON.stringify(snapshot))
}

function isTauriRuntime(): boolean {
  return '__TAURI_INTERNALS__' in window
}

function emitBrowserOutput(sessionId: string, text: string): void {
  const data = Array.from(new TextEncoder().encode(text))
  browserOutputHandlers.forEach((handler) => handler({ sessionId, data }))
}

export async function healthCheck(): Promise<HealthResponse> {
  if (!isTauriRuntime()) {
    return { status: 'ok', protocolVersion: 1, appVersion: 'browser-preview' }
  }

  return invoke<HealthResponse>('health_check')
}

export async function openExternalUrl(url: string): Promise<void> {
  if (!isTauriRuntime()) {
    window.open(url, '_blank', 'noopener,noreferrer')
    return
  }
  await invoke('open_external_url', { url })
}

export async function loadSettings(): Promise<TerminalSettings> {
  if (!isTauriRuntime()) return JSON.parse(localStorage.getItem('terminalt-terminal-settings-v1') ?? 'null') as TerminalSettings
  return invoke<TerminalSettings>('load_settings')
}

export async function saveSettings(settings: TerminalSettings): Promise<void> {
  if (!isTauriRuntime()) { localStorage.setItem('terminalt-terminal-settings-v1', JSON.stringify(settings)); return }
  await invoke('save_settings', { settings })
}

export async function saveWindowState(state: { x: number; y: number; width: number; height: number; maximized: boolean }): Promise<void> {
  if (isTauriRuntime()) await invoke('save_window_state', { state })
}

export async function loadWorkspace(): Promise<WorkspaceLoadResult> {
  if (!isTauriRuntime()) {
    try {
      const snapshot = JSON.parse(localStorage.getItem('terminalt-workspace-v1') ?? 'null') as WorkspaceSnapshot | null
      return { snapshot: snapshot ?? { schemaVersion: 2, tabs: [], recentlyClosed: [] } }
    } catch {
      return { snapshot: { schemaVersion: 2, tabs: [], recentlyClosed: [] }, warningCode: 'WORKSPACE-SCHEMA-INVALID' }
    }
  }
  return invoke<WorkspaceLoadResult>('load_workspace')
}

export async function saveWorkspace(snapshot: WorkspaceSnapshot): Promise<void> {
  if (!isTauriRuntime()) { localStorage.setItem('terminalt-workspace-v1', JSON.stringify(snapshot)); return }
  await invoke('save_workspace', { snapshot })
}

export async function loadQuickCommands(): Promise<QuickCommandSnapshot> {
  if (!isTauriRuntime()) return JSON.parse(localStorage.getItem('terminalt-quick-commands-v1') ?? '{"schemaVersion":2,"groups":[{"id":"default","name":"常用命令"}],"commands":[]}') as QuickCommandSnapshot
  return invoke<QuickCommandSnapshot>('load_quick_commands')
}

export async function saveQuickCommands(snapshot: QuickCommandSnapshot): Promise<QuickCommandSnapshot> {
  if (!isTauriRuntime()) { localStorage.setItem('terminalt-quick-commands-v1', JSON.stringify(snapshot)); return snapshot }
  return invoke<QuickCommandSnapshot>('save_quick_commands', { snapshot })
}

export async function exportQuickCommands(path: string): Promise<QuickCommandTransferSummary> {
  if (!isTauriRuntime()) {
    const snap = await loadQuickCommands()
    return { groups: snap.groups.length, commands: snap.commands.length, path }
  }
  return invoke<QuickCommandTransferSummary>('export_quick_commands', { path })
}

export async function importQuickCommands(path: string, replace = false): Promise<QuickCommandTransferSummary> {
  if (!isTauriRuntime()) {
    const snap = await loadQuickCommands()
    return { groups: snap.groups.length, commands: snap.commands.length, path }
  }
  return invoke<QuickCommandTransferSummary>('import_quick_commands', { path, replace })
}

export async function collectServerMetrics(sessionId: string): Promise<ServerMetricsSnapshot> {
  if (!isTauriRuntime()) {
    return {
      sessionId,
      capturedAt: new Date().toISOString(),
      platform: 'linux',
      uptimeSeconds: 86423,
      load: [0.18, 0.24, 0.21],
      memory: { total: 8_589_934_592, used: 3_221_225_472, available: 5_368_709_120 },
      system: {
        hostname: 'preview-node-01',
        osName: 'Ubuntu 24.04 LTS',
        kernel: '6.8.0-generic',
        arch: 'x86_64',
        ipAddresses: ['10.24.1.18'],
        cpuCores: 4,
      },
      cpu: {
        totalPercent: 22.4,
        corePercents: [28.0, 18.5, 24.2, 18.9],
        userPercent: 16.2,
        systemPercent: 5.4,
        iowaitPercent: 0.8,
        sampleMode: 'delta',
      },
      disks: [
        { mountPoint: '/', filesystem: '/dev/vda1', totalBytes: 107_374_182_400, usedBytes: 42_949_672_960, availableBytes: 64_424_509_440, usagePercent: 40.0 },
      ],
      diskIo: { readBytesPerSec: 128_000, writeBytesPerSec: 64_000, totalReadBytes: 1_048_576_000, totalWriteBytes: 524_288_000 },
      networks: [
        { name: 'eth0', rxBytesPerSec: 512_000, txBytesPerSec: 196_000, totalRxBytes: 8_589_934_592, totalTxBytes: 3_221_225_472 },
      ],
    }
  }
  return invoke<ServerMetricsSnapshot>('collect_server_metrics', { sessionId })
}

export async function listRemoteProcesses(sessionId: string, limit = 100): Promise<RemoteProcessList> {
  if (!isTauriRuntime()) {
    return {
      sessionId,
      capturedAt: new Date().toISOString(),
      totalCount: 2,
      processes: [
        { pid: 1420, ppid: 1, user: 'deploy', cpuPercent: 12.4, memoryPercent: 3.1, rssBytes: 134_217_728, state: 'S', command: 'node', args: 'node server.js' },
        { pid: 980, ppid: 1, user: 'postgres', cpuPercent: 4.2, memoryPercent: 6.4, rssBytes: 268_435_456, state: 'S', command: 'postgres', args: 'postgres -D /var/lib/postgresql' },
      ],
    }
  }
  return invoke<RemoteProcessList>('list_remote_processes', { sessionId, limit })
}

export async function signalRemoteProcess(sessionId: string, pid: number, signal: ProcessSignal): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('signal_remote_process', { sessionId, pid, signal })
}

export async function batchExecRemoteCommands(request: BatchExecRequest): Promise<BatchExecResult> {
  if (!isTauriRuntime()) {
    const results = request.sessionIds.map((sessionId) => ({
      sessionId,
      status: 'succeeded' as const,
      exitCode: 0,
      stdout: `preview-ok: ${request.command}\n`,
      stderr: '',
      truncated: false,
      durationMs: 42,
    }))
    return { operationId: request.operationId, total: results.length, succeeded: results.length, failed: 0, durationMs: 45, results }
  }
  return invoke<BatchExecResult>('batch_exec_remote_commands', { request })
}

export async function startSessionLog(request: StartSessionLogRequest): Promise<SessionLogStatus> {
  if (!isTauriRuntime()) {
    return {
      sessionId: request.sessionId,
      format: request.format,
      path: request.path,
      active: true,
      stripAnsi: request.stripAnsi ?? true,
      startedAt: new Date().toISOString(),
      bytesWritten: 0,
      eventCount: 0,
      droppedChunks: 0,
    }
  }
  return invoke<SessionLogStatus>('start_session_log', { request })
}

export async function stopSessionLog(sessionId: string, format: SessionLogFormat): Promise<SessionLogStatus> {
  if (!isTauriRuntime()) {
    return {
      sessionId,
      format,
      path: 'preview.log',
      active: false,
      stripAnsi: true,
      startedAt: new Date().toISOString(),
      bytesWritten: 0,
      eventCount: 0,
      droppedChunks: 0,
    }
  }
  return invoke<SessionLogStatus>('stop_session_log', { sessionId, format })
}

export async function listSessionLogs(sessionId?: string): Promise<SessionLogStatus[]> {
  if (!isTauriRuntime()) return []
  return invoke<SessionLogStatus[]>('list_session_logs', { sessionId: sessionId ?? null })
}

export async function exportSessionScrollback(path: string, content: string): Promise<ScrollbackExportSummary> {
  if (!isTauriRuntime()) {
    return { path, bytesWritten: content.length, lineCount: content.split('\n').length }
  }
  return invoke<ScrollbackExportSummary>('export_session_scrollback', { path, content })
}

export async function readCastRecording(path: string): Promise<CastRecordingData> {
  if (!isTauriRuntime()) {
    return {
      path,
      header: { version: 2, width: 80, height: 24, title: 'Preview Recording' },
      durationSeconds: 1.5,
      events: [
        { time: 0.1, kind: 'o', data: '\u001b[32mPreview cast playback\u001b[0m\r\n' },
        { time: 1.5, kind: 'o', data: '$ uname -a\r\nLinux preview 6.8.0\r\n' },
      ],
    }
  }
  return invoke<CastRecordingData>('read_cast_recording', { path })
}
export async function readRemoteText(sessionId: string, path: string): Promise<RemoteTextFile> {
  if (!isTauriRuntime()) {
    const content = '# TerminalT remote editor\n\nUTF-8 preview file.\n'
    return {
      path,
      content,
      size: content.length,
      totalSize: content.length,
      truncated: false,
      readOnly: false,
      lineEnding: 'lf',
      encoding: 'utf-8',
      modifiedAt: new Date().toISOString(),
      permissionMode: 0o644,
      version: 'preview-v1',
    }
  }
  return invoke<RemoteTextFile>('read_remote_text', { sessionId, path })
}
export async function saveRemoteText(sessionId: string, file: Pick<RemoteTextFile, 'path' | 'content' | 'version'>, overwrite = false): Promise<RemoteTextFile> {
  if (!isTauriRuntime()) {
    const size = new TextEncoder().encode(file.content).length
    return {
      ...file,
      size,
      totalSize: size,
      truncated: false,
      readOnly: false,
      lineEnding: file.content.includes('\r\n') ? 'crlf' : 'lf',
      encoding: file.content.startsWith('\uFEFF') ? 'utf-8-bom' : 'utf-8',
      modifiedAt: new Date().toISOString(),
      permissionMode: 0o644,
      version: crypto.randomUUID(),
    }
  }
  return invoke<RemoteTextFile>('save_remote_text', { sessionId, path: file.path, content: file.content, expectedVersion: file.version, overwrite })
}

export async function listConnectionAssets(): Promise<ConnectionAssetSnapshot> {
  if (!isTauriRuntime()) return readPreviewAssets()
  return invoke<ConnectionAssetSnapshot>('list_connection_assets')
}

export async function saveConnectionProfile(request: SaveConnectionRequest): Promise<ConnectionProfile> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets()
    const now = new Date().toISOString()
    const existing = assets.connections.find((item) => item.id === request.id)
    const linkedIdentity = request.identityId ? (assets.identities ?? []).find((item) => item.id === request.identityId) : undefined
    const profile: ConnectionProfile = {
      id: request.id ?? crypto.randomUUID(),
      name: request.name,
      host: request.host,
      port: request.port,
      username: linkedIdentity ? linkedIdentity.username : request.username,
      authType: linkedIdentity ? linkedIdentity.authType : request.authType,
      credentialRef: !linkedIdentity && request.rememberCredential && ['password', 'privateKey'].includes(request.authType) ? `TerminalT/preview/${request.id ?? 'new'}` : undefined,
      privateKeyPath: linkedIdentity ? linkedIdentity.privateKeyPath : request.privateKeyPath,
      groupId: request.groupId,
      note: request.note,
      agentKeyFingerprint: linkedIdentity ? linkedIdentity.agentKeyFingerprint : request.agentKeyFingerprint,
      identityId: linkedIdentity?.id,
      proxy: request.proxy ? {
        proxyType: request.proxy.proxyType,
        host: request.proxy.host,
        port: request.proxy.port,
        username: request.proxy.username,
        credentialRef: request.proxy.rememberCredential ? `TerminalT/preview/${request.id ?? 'new'}/proxy` : undefined,
      } : undefined,
      jumpHostIds: request.jumpHostIds,
      environmentTag: request.environmentTag,
      tags: request.tags ?? [],
      favorite: Boolean(request.favorite),
      forwardAgent: Boolean(request.forwardAgent),
      startupCommand: request.startupCommand,
      termType: request.termType ?? 'xterm-256color',
      sendEnv: request.sendEnv ?? [],
      encoding: request.encoding ?? 'utf-8',
      compression: Boolean(request.compression),
      algorithmPolicy: request.algorithmPolicy ?? 'strict',
      timeoutSeconds: request.timeoutSeconds,
      lastConnectedAt: existing?.lastConnectedAt,
      createdAt: existing?.createdAt ?? now,
      updatedAt: now,
    }
    assets.connections = assets.connections.filter((item) => item.id !== profile.id)
    assets.connections.push(profile)
    writePreviewAssets(assets)
    return profile
  }
  return invoke<ConnectionProfile>('save_connection_profile', { request })
}

export async function saveIdentityProfile(request: SaveIdentityRequest): Promise<IdentityProfile> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets()
    const now = new Date().toISOString()
    const existing = (assets.identities ?? []).find((item) => item.id === request.id)
    const id = request.id ?? crypto.randomUUID()
    const identity: IdentityProfile = {
      id,
      name: request.name,
      username: request.username,
      authType: request.authType,
      credentialRef: request.rememberCredential && ['password', 'privateKey'].includes(request.authType) ? `TerminalT/preview/identity/${id}` : undefined,
      privateKeyPath: request.privateKeyPath,
      agentKeyFingerprint: request.agentKeyFingerprint,
      note: request.note,
      createdAt: existing?.createdAt ?? now,
      updatedAt: now,
    }
    assets.identities = [...(assets.identities ?? []).filter((item) => item.id !== id), identity]
    writePreviewAssets(assets)
    return identity
  }
  return invoke<IdentityProfile>('save_identity_profile', { request })
}

export async function deleteIdentityProfile(identityId: string): Promise<void> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets()
    if (assets.connections.some((item) => item.identityId === identityId)) throw new Error('该凭据模板正被连接配置引用')
    assets.identities = (assets.identities ?? []).filter((item) => item.id !== identityId)
    writePreviewAssets(assets)
    return
  }
  await invoke('delete_identity_profile', { identityId })
}

export async function toggleConnectionFavorite(connectionId: string, favorite: boolean): Promise<ConnectionProfile> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets()
    const target = assets.connections.find((item) => item.id === connectionId)
    if (!target) throw new Error('连接不存在')
    target.favorite = favorite
    target.updatedAt = new Date().toISOString()
    writePreviewAssets(assets)
    return target
  }
  return invoke<ConnectionProfile>('toggle_connection_favorite', { connectionId, favorite })
}

export async function moveConnectionsToGroup(connectionIds: string[], targetGroupId: string): Promise<number> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets()
    const selected = new Set(connectionIds)
    let count = 0
    assets.connections = assets.connections.map((item) => {
      if (!selected.has(item.id)) return item
      count += 1
      return { ...item, groupId: targetGroupId, updatedAt: new Date().toISOString() }
    })
    writePreviewAssets(assets)
    return count
  }
  return invoke<number>('move_connections_to_group', { connectionIds, targetGroupId })
}

export async function deleteConnectionsBatch(connectionIds: string[]): Promise<number> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets()
    const selected = new Set(connectionIds)
    const before = assets.connections.length
    assets.connections = assets.connections.filter((item) => !selected.has(item.id))
    writePreviewAssets(assets)
    return before - assets.connections.length
  }
  return invoke<number>('delete_connections_batch', { connectionIds })
}

export async function generateSshKey(request: GenerateSshKeyRequest): Promise<GeneratedSshKeyInfo> {
  if (!isTauriRuntime()) {
    return {
      privateKeyPath: request.outputPath,
      publicKeyPath: `${request.outputPath}.pub`,
      algorithm: request.algorithm,
      fingerprintSha256: 'SHA256:PreviewGeneratedKeyFingerprint',
      publicKeyOpenssh: `ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPreviewKey ${request.comment ?? 'terminalt@preview'}`,
      encrypted: Boolean(request.passphrase),
    }
  }
  return invoke<GeneratedSshKeyInfo>('generate_ssh_key', { request })
}

export async function deploySshPublicKey(request: DeployPublicKeyRequest): Promise<DeployPublicKeyResult> {
  if (!isTauriRuntime()) {
    return { remotePath: '/home/preview/.ssh/authorized_keys', fingerprintSha256: 'SHA256:PreviewDeployedKey', alreadyPresent: false }
  }
  return invoke<DeployPublicKeyResult>('deploy_ssh_public_key', { request })
}

export async function previewSshConfigImport(path?: string): Promise<SshConfigImportPreview> {
  if (!isTauriRuntime()) {
    return {
      sourcePath: path || '~/.ssh/config (预览模拟)',
      entries: [
        {
          alias: 'demo-prod', host: '10.0.1.10', port: 22, username: 'deploy', authType: 'privateKey',
          privateKeyPath: '~/.ssh/id_ed25519', identityFileMissing: false, jumpHostAliases: ['demo-bastion'],
          forwardAgent: false, compression: true, timeoutSeconds: 15, sendEnv: [], tunnels: [],
        },
      ],
      warnings: [],
    }
  }
  return invoke<SshConfigImportPreview>('preview_ssh_config_import', { path: path || null })
}

export async function commitSshConfigImport(request: CommitSshConfigImportRequest): Promise<SshConfigImportResult> {
  if (!isTauriRuntime()) {
    return { importedConnections: request.selectedAliases.length, overwrittenConnections: 0, skippedConnections: 0, importedTunnels: 0, warnings: [] }
  }
  return invoke<SshConfigImportResult>('commit_ssh_config_import', { request })
}

export async function copyConnectionProfile(connectionId: string): Promise<ConnectionProfile> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets()
    const source = assets.connections.find((item) => item.id === connectionId)
    if (!source) throw new Error('连接不存在')
    const now = new Date().toISOString()
    const copy = { ...source, id: crypto.randomUUID(), name: `${source.name} - 副本`, credentialRef: undefined, createdAt: now, updatedAt: now, lastConnectedAt: undefined }
    assets.connections.push(copy)
    writePreviewAssets(assets)
    return copy
  }
  return invoke<ConnectionProfile>('copy_connection_profile', { connectionId })
}

export async function deleteConnectionProfile(connectionId: string): Promise<void> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets(); assets.connections = assets.connections.filter((item) => item.id !== connectionId); writePreviewAssets(assets); return
  }
  await invoke('delete_connection_profile', { connectionId })
}

export async function saveTunnelProfile(request: SaveTunnelRequest): Promise<TunnelProfile> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets(); const now = new Date().toISOString()
    const existing = assets.tunnels?.find((item) => item.id === request.id)
    const profile: TunnelProfile = { ...request, id: request.id ?? crypto.randomUUID(), createdAt: existing?.createdAt ?? now, updatedAt: now }
    delete (profile as TunnelProfile & { allowNonLoopback?: boolean }).allowNonLoopback
    assets.tunnels = [...(assets.tunnels ?? []).filter((item) => item.id !== profile.id), profile]
    writePreviewAssets(assets); return profile
  }
  return invoke<TunnelProfile>('save_tunnel_profile', { request })
}

export async function deleteTunnelProfile(tunnelId: string): Promise<void> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets(); assets.tunnels = (assets.tunnels ?? []).filter((item) => item.id !== tunnelId); writePreviewAssets(assets); return
  }
  await invoke('delete_tunnel_profile', { tunnelId })
}

export async function copyTunnelProfile(tunnelId: string): Promise<TunnelProfile> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets(); const source = assets.tunnels?.find((item) => item.id === tunnelId)
    if (!source) throw new Error('隧道不存在')
    const now = new Date().toISOString()
    const copy = { ...source, id: crypto.randomUUID(), name: `${source.name} - 副本`, bindPort: 0, createdAt: now, updatedAt: now }
    assets.tunnels = [...(assets.tunnels ?? []), copy]; writePreviewAssets(assets); return copy
  }
  return invoke<TunnelProfile>('copy_tunnel_profile', { tunnelId })
}

export async function listRuntimeTunnels(): Promise<TunnelRuntimeState[]> {
  if (!isTauriRuntime()) return []
  return invoke<TunnelRuntimeState[]>('list_runtime_tunnels')
}

export async function startTunnel(sessionId: string, tunnelId: string): Promise<TunnelRuntimeState> {
  if (!isTauriRuntime()) {
    const state: TunnelRuntimeState = { runtimeId: crypto.randomUUID(), profileId: tunnelId, sessionId, status: 'running', boundPort: 0, activeConnections: 0, bytesUp: 0, bytesDown: 0 }
    browserTunnelHandlers.forEach((handler) => handler({ tunnel: state })); return state
  }
  return invoke<TunnelRuntimeState>('start_tunnel', { sessionId, tunnelId })
}

export async function stopTunnel(runtimeId: string): Promise<TunnelRuntimeState> {
  if (!isTauriRuntime()) throw new Error('浏览器预览中没有持久运行的隧道')
  return invoke<TunnelRuntimeState>('stop_tunnel', { runtimeId })
}

export async function onTunnelStatus(handler: (payload: TunnelStatusPayload) => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) { browserTunnelHandlers.add(handler); return () => browserTunnelHandlers.delete(handler) }
  return listen<TunnelStatusPayload>('tunnel-status', ({ payload }) => handler(payload))
}

export async function saveConnectionGroup(name: string, id?: string, parentGroupId?: string): Promise<ConnectionGroup> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets(); const now = new Date().toISOString()
    const group: ConnectionGroup = { id: id ?? crypto.randomUUID(), name, parentGroupId: parentGroupId || undefined, createdAt: assets.groups.find((item) => item.id === id)?.createdAt ?? now, updatedAt: now }
    assets.groups = assets.groups.filter((item) => item.id !== group.id); assets.groups.push(group); writePreviewAssets(assets); return group
  }
  return invoke<ConnectionGroup>('save_connection_group', { request: { id, name, parentGroupId: parentGroupId || null } })
}

export async function deleteConnectionGroup(groupId: string): Promise<void> {
  if (!isTauriRuntime()) {
    const assets = readPreviewAssets(); assets.groups = assets.groups.filter((item) => item.id !== groupId); assets.connections = assets.connections.map((item) => item.groupId === groupId ? { ...item, groupId: assets.defaultGroupId } : item); writePreviewAssets(assets); return
  }
  await invoke('delete_connection_group', { groupId })
}

export async function recordRecentTarget(target: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('record_recent_target', { target })
}

export async function clearRecentTargets(): Promise<void> {
  if (!isTauriRuntime()) { const assets = readPreviewAssets(); assets.recentTargets = []; writePreviewAssets(assets); return }
  await invoke('clear_recent_targets')
}

export async function exportConnectionAssets(path: string): Promise<AssetTransferSummary> {
  return invoke<AssetTransferSummary>('export_connection_assets', { path })
}

export async function importConnectionAssets(path: string): Promise<AssetTransferSummary> {
  return invoke<AssetTransferSummary>('import_connection_assets', { path })
}

export async function listHostKeys(): Promise<StoredHostKeyRecord[]> {
  if (!isTauriRuntime()) return []
  return invoke<StoredHostKeyRecord[]>('list_host_keys')
}

export async function deleteHostKey(host: string, port: number): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('delete_host_key', { host, port })
}

export async function clearHostKeys(): Promise<void> { if (isTauriRuntime()) await invoke('clear_host_keys') }

export async function diagnosticsPath(): Promise<string> { return isTauriRuntime() ? invoke<string>('diagnostics_path') : '浏览器预览无日志目录' }
export async function clearDiagnostics(): Promise<void> { if (isTauriRuntime()) await invoke('clear_diagnostics') }
export async function exportDiagnostics(path: string): Promise<{ files: number; path: string }> { return invoke('export_diagnostics', { path }) }

export async function createMockSession(title = '架构验证会话'): Promise<SessionState> {
  if (!isTauriRuntime()) {
    const session: SessionState = {
      id: crypto.randomUUID(),
      title,
      status: 'connected',
      startedAt: new Date().toISOString(),
    }
    window.setTimeout(() => {
      browserStatusHandlers.forEach((handler) =>
        handler({ sessionId: session.id, status: 'connected' }),
      )
      emitBrowserOutput(
        session.id,
        '\u001b[38;2;50;215;168mTerminalT mock session ready.\u001b[0m\r\n' +
          'IPC protocol v1 · UTF-8: 中文 / 🚀\r\n\u001b[36mterminalt\u001b[0m $ ',
      )
    }, 80)
    return session
  }

  return invoke<SessionState>('create_mock_session')
}

export async function writeMockSession(sessionId: string, input: string): Promise<void> {
  const data = Array.from(new TextEncoder().encode(input))
  if (!isTauriRuntime()) {
    emitBrowserOutput(sessionId, input)
    if (input === '\r') {
      emitBrowserOutput(sessionId, '\n\u001b[36mterminalt\u001b[0m $ ')
    }
    return
  }

  await invoke('write_mock_session', { sessionId, data })
}

export async function resizeMockSession(
  sessionId: string,
  size: TerminalSize,
): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('resize_mock_session', { sessionId, ...size })
}

export async function closeMockSession(sessionId: string): Promise<void> {
  if (!isTauriRuntime()) {
    browserStatusHandlers.forEach((handler) =>
      handler({ sessionId, status: 'disconnected', message: '会话已关闭', reasonCode: 'USER-CLOSED', retryable: false, intentional: true }),
    )
    return
  }
  await invoke('close_mock_session', { sessionId })
}

export async function inspectSshHostKey(
  operationId: string,
  request: Pick<ConnectionRequest, 'host' | 'port' | 'timeoutSeconds' | 'proxy' | 'compression' | 'algorithmPolicy'>,
): Promise<HostKeyInspection> {
  if (!isTauriRuntime()) {
    browserProgressHandlers.forEach((handler) => handler({
      operationId,
      status: 'host-key-check',
      message: '正在获取服务器指纹',
    }))
    await new Promise((resolve) => window.setTimeout(resolve, 120))
    return {
      host: request.host,
      port: request.port,
      algorithm: 'ssh-ed25519',
      fingerprintSha256: 'SHA256:BrowserPreviewFingerprint',
      status: 'unknown',
    }
  }
  return invoke<HostKeyInspection>('inspect_ssh_host_key', {
    operationId,
    host: request.host,
    port: request.port,
    timeoutSeconds: request.timeoutSeconds,
    proxy: request.proxy,
    compression: request.compression ?? false,
    algorithmPolicy: request.algorithmPolicy ?? 'strict',
  })
}

export async function inspectSavedSshHostKey(
  operationId: string,
  connectionId: string,
  temporarySecret: string | undefined,
  keepalive: KeepaliveOptions,
): Promise<HostKeyInspection> {
  if (!isTauriRuntime()) {
    const profile = readPreviewAssets().connections.find((item) => item.id === connectionId)
    if (!profile) throw new Error('连接不存在')
    return inspectSshHostKey(operationId, toPreviewRequest(profile, temporarySecret))
  }
  return invoke<HostKeyInspection>('inspect_saved_ssh_host_key', {
    operationId,
    connectionId,
    temporarySecret,
    keepalive,
  })
}

export async function testSshConnection(
  operationId: string,
  request: ConnectionRequest,
  approval: HostKeyApproval,
): Promise<ConnectionTestResult> {
  if (!isTauriRuntime()) {
    await new Promise((resolve) => window.setTimeout(resolve, 160))
    return {
      elapsedMillis: 186,
      hostKey: {
        host: request.host,
        port: request.port,
        algorithm: 'ssh-ed25519',
        fingerprintSha256: approval.fingerprintSha256,
        status: 'trusted',
      },
    }
  }
  return invoke<ConnectionTestResult>('test_ssh_connection', {
    operationId,
    request,
    approval,
  })
}

export async function connectSsh(
  operationId: string,
  request: ConnectionRequest,
  approval: HostKeyApproval,
): Promise<SessionState> {
  if (!isTauriRuntime()) return createMockSession(request.name)
  return invoke<SessionState>('connect_ssh', { operationId, request, approval })
}

export async function testSavedConnection(
  operationId: string,
  connectionId: string,
  temporarySecret: string | undefined,
  approval: HostKeyApproval,
  keepalive: KeepaliveOptions,
): Promise<ConnectionTestResult> {
  if (!isTauriRuntime()) {
    const profile = readPreviewAssets().connections.find((item) => item.id === connectionId)
    if (!profile) throw new Error('连接不存在')
    return testSshConnection(operationId, toPreviewRequest(profile, temporarySecret), approval)
  }
  return invoke<ConnectionTestResult>('test_saved_connection', {
    operationId,
    request: { connectionId, temporarySecret, approval, keepalive },
  })
}

export async function connectSavedConnection(
  operationId: string,
  connectionId: string,
  temporarySecret: string | undefined,
  approval: HostKeyApproval,
  keepalive: KeepaliveOptions,
): Promise<SessionState> {
  if (!isTauriRuntime()) {
    const profile = readPreviewAssets().connections.find((item) => item.id === connectionId)
    if (!profile) throw new Error('连接不存在')
    return connectSsh(operationId, toPreviewRequest(profile, temporarySecret), approval)
  }
  return invoke<SessionState>('connect_saved_connection', {
    operationId,
    request: { connectionId, temporarySecret, approval, keepalive },
  })
}

export async function reconnectSsh(
  operationId: string,
  sessionId: string,
  request: ConnectionRequest,
  approval: HostKeyApproval,
): Promise<SessionState> {
  if (!isTauriRuntime()) {
    await new Promise((resolve) => window.setTimeout(resolve, 120))
    const session: SessionState = {
      id: sessionId,
      title: request.name,
      status: 'connected',
      startedAt: new Date().toISOString(),
    }
    browserStatusHandlers.forEach((handler) => handler({ sessionId, status: 'connected' }))
    emitBrowserOutput(sessionId, '\u001b[32mReconnected.\u001b[0m\r\n\u001b[36mterminalt\u001b[0m $ ')
    return session
  }
  return invoke<SessionState>('reconnect_ssh', { operationId, sessionId, request, approval })
}

export async function reconnectSavedConnection(
  operationId: string,
  sessionId: string,
  connectionId: string,
  temporarySecret: string | undefined,
  approval: HostKeyApproval,
  keepalive: KeepaliveOptions,
): Promise<SessionState> {
  if (!isTauriRuntime()) {
    const profile = readPreviewAssets().connections.find((item) => item.id === connectionId)
    if (!profile) throw new Error('连接不存在')
    return reconnectSsh(operationId, sessionId, toPreviewRequest(profile, temporarySecret), approval)
  }
  return invoke<SessionState>('reconnect_saved_connection', {
    operationId,
    request: { sessionId, connectionId, temporarySecret, approval, keepalive },
  })
}

export async function autoReconnectSavedConnection(
  operationId: string,
  sessionId: string,
  connectionId: string,
  keepalive: KeepaliveOptions,
): Promise<SessionState> {
  if (!isTauriRuntime()) {
    const profile = readPreviewAssets().connections.find((item) => item.id === connectionId)
    if (!profile) throw { code: 'WORKSPACE-CONNECTION-MISSING', category: 'workspace', message: '保存的连接已不存在', retryable: false }
    return reconnectSsh(operationId, sessionId, toPreviewRequest(profile), { fingerprintSha256: 'SHA256:BrowserPreviewFingerprint', action: 'useTrusted' })
  }
  return invoke<SessionState>('auto_reconnect_saved_connection', { operationId, sessionId, connectionId, keepalive })
}

function toPreviewRequest(profile: ConnectionProfile, secret?: string): ConnectionRequest {
  return {
    name: profile.name,
    host: profile.host,
    port: profile.port,
    username: profile.username,
    authType: profile.authType,
    password: profile.authType === 'password' ? secret ?? 'preview-stored-secret' : '',
    privateKeyPath: profile.privateKeyPath ?? '',
    privateKeyPassphrase: profile.authType === 'privateKey' ? secret ?? '' : '',
    agentKeyFingerprint: profile.agentKeyFingerprint,
    proxy: profile.proxy ? {
      proxyType: profile.proxy.proxyType,
      host: profile.proxy.host,
      port: profile.proxy.port,
      username: profile.proxy.username,
      password: undefined,
    } : undefined,
    timeoutSeconds: profile.timeoutSeconds,
    keepaliveEnabled: true,
    keepaliveSeconds: 30,
    columns: 80,
    rows: 24,
  }
}

const previewLocalProfilesKey = 'terminalt-preview-local-profiles-v1'

const previewDetectedShells: DetectedLocalShell[] = [
  { id: 'detected-pwsh', name: 'PowerShell 7', shellKind: 'pwsh', executable: 'pwsh.exe', args: [], available: true },
  { id: 'detected-powershell', name: 'Windows PowerShell', shellKind: 'powershell', executable: 'powershell.exe', args: [], available: true },
  { id: 'detected-cmd', name: '命令提示符 (CMD)', shellKind: 'cmd', executable: 'cmd.exe', args: [], available: true },
]

function readPreviewLocalProfiles(): LocalProfileSnapshot {
  try {
    const raw = localStorage.getItem(previewLocalProfilesKey)
    if (raw) return JSON.parse(raw) as LocalProfileSnapshot
  } catch {
    // ignore corrupt preview storage
  }
  return { schemaVersion: 1, profiles: [] }
}

function writePreviewLocalProfiles(snapshot: LocalProfileSnapshot): void {
  localStorage.setItem(previewLocalProfilesKey, JSON.stringify(snapshot))
}

export async function detectLocalShells(): Promise<DetectedLocalShell[]> {
  if (!isTauriRuntime()) return previewDetectedShells
  return invoke<DetectedLocalShell[]>('detect_local_shells')
}

export async function listLocalProfiles(): Promise<LocalProfileSnapshot> {
  if (!isTauriRuntime()) return readPreviewLocalProfiles()
  return invoke<LocalProfileSnapshot>('list_local_profiles')
}

export async function saveLocalProfile(request: SaveLocalProfileRequest): Promise<LocalTerminalProfile> {
  if (!isTauriRuntime()) {
    const snapshot = readPreviewLocalProfiles()
    const now = new Date().toISOString()
    const existing = snapshot.profiles.find((item) => item.id === request.id)
    const profile: LocalTerminalProfile = {
      id: request.id ?? crypto.randomUUID(),
      name: request.name,
      shellKind: request.shellKind,
      executable: request.executable,
      args: request.args,
      workingDirectory: request.workingDirectory,
      env: request.env,
      createdAt: existing?.createdAt ?? now,
      updatedAt: now,
    }
    snapshot.profiles = [...snapshot.profiles.filter((item) => item.id !== profile.id), profile]
    writePreviewLocalProfiles(snapshot)
    return profile
  }
  return invoke<LocalTerminalProfile>('save_local_profile', { request })
}

export async function deleteLocalProfile(profileId: string): Promise<void> {
  if (!isTauriRuntime()) {
    const snapshot = readPreviewLocalProfiles()
    snapshot.profiles = snapshot.profiles.filter((item) => item.id !== profileId)
    if (snapshot.defaultProfileId === profileId) snapshot.defaultProfileId = undefined
    writePreviewLocalProfiles(snapshot)
    return
  }
  await invoke('delete_local_profile', { profileId })
}

export async function setDefaultLocalProfile(profileId?: string): Promise<LocalProfileSnapshot> {
  if (!isTauriRuntime()) {
    const snapshot = readPreviewLocalProfiles()
    snapshot.defaultProfileId = profileId || undefined
    writePreviewLocalProfiles(snapshot)
    return snapshot
  }
  return invoke<LocalProfileSnapshot>('set_default_local_profile', { profileId: profileId ?? null })
}

export async function startLocalSession(request: StartLocalSessionRequest): Promise<SessionState> {
  if (!isTauriRuntime()) {
    const session: SessionState = {
      id: crypto.randomUUID(),
      title: request.title ?? '本地终端 (预览)',
      status: 'connected',
      startedAt: new Date().toISOString(),
      backend: 'localPty',
    }
    window.setTimeout(() => {
      browserStatusHandlers.forEach((handler) => handler({ sessionId: session.id, status: 'connected' }))
      emitBrowserOutput(
        session.id,
        `\u001b[38;2;50;215;168m${session.title} (浏览器预览模拟)\u001b[0m\r\nPS C:\\Users\\TerminalT> `,
      )
    }, 60)
    return session
  }
  return invoke<SessionState>('start_local_session', { request })
}

export async function restartLocalSession(sessionId: string, request: StartLocalSessionRequest): Promise<SessionState> {
  if (!isTauriRuntime()) {
    const session: SessionState = {
      id: sessionId,
      title: request.title ?? '本地终端 (预览)',
      status: 'connected',
      startedAt: new Date().toISOString(),
      backend: 'localPty',
    }
    browserStatusHandlers.forEach((handler) => handler({ sessionId, status: 'connected' }))
    emitBrowserOutput(sessionId, '\r\n\u001b[32mLocal shell restarted.\u001b[0m\r\nPS C:\\Users\\TerminalT> ')
    return session
  }
  return invoke<SessionState>('restart_local_session', { sessionId, request })
}

export async function cancelOperation(operationId: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('cancel_operation', { operationId })
}

export async function listenToAuthenticationPrompt(handler: AuthenticationPromptHandler): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => undefined
  return listen<AuthenticationPromptPayload>('authentication-prompt', (event) => handler(event.payload))
}

export async function respondAuthenticationPrompt(response: AuthenticationPromptResponse): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('respond_authentication_prompt', { response })
}

export async function listSshAgentIdentities(): Promise<AgentIdentityInfo[]> {
  if (!isTauriRuntime()) {
    return [{ fingerprintSha256: 'SHA256:PREVIEW', algorithm: 'ssh-ed25519', comment: 'preview@example' }]
  }
  return invoke<AgentIdentityInfo[]>('list_ssh_agent_identities')
}

export async function listenToSessionOutput(handler: OutputHandler): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    browserOutputHandlers.add(handler)
    return () => browserOutputHandlers.delete(handler)
  }
  return listen<SessionOutputPayload>('session-output', (event) => handler(event.payload))
}

export async function listenToSessionStatus(handler: StatusHandler): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    browserStatusHandlers.add(handler)
    return () => browserStatusHandlers.delete(handler)
  }
  return listen<SessionStatusPayload>('session-status', (event) => handler(event.payload))
}

export async function listenToConnectionProgress(handler: ProgressHandler): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    browserProgressHandlers.add(handler)
    return () => browserProgressHandlers.delete(handler)
  }
  return listen<ConnectionProgressPayload>('connection-progress', (event) => handler(event.payload))
}

export async function writeSession(sessionId: string, input: string): Promise<void> {
  const data = Array.from(new TextEncoder().encode(input))
  if (!isTauriRuntime()) return writeMockSession(sessionId, input)
  await invoke('write_session', { sessionId, data })
}

export async function resizeSession(sessionId: string, size: TerminalSize): Promise<void> {
  if (!isTauriRuntime()) return resizeMockSession(sessionId, size)
  await invoke('resize_session', { sessionId, ...size })
}

export async function closeSession(sessionId: string): Promise<void> {
  if (!isTauriRuntime()) return closeMockSession(sessionId)
  await invoke('close_session', { sessionId })
}

export async function listRemoteDirectory(
  sessionId: string,
  path?: string,
  cursor?: string,
): Promise<RemoteDirectoryListing> {
  if (!isTauriRuntime()) {
    const directory = path ?? '/home/terminalt'
    return {
      path: directory,
      parentPath: directory === '/' ? undefined : directory.slice(0, directory.lastIndexOf('/')) || '/',
      truncated: false,
      entries: [
        { name: 'projects', path: `${directory.replace(/\/$/, '')}/projects`, kind: 'directory', size: 0, modifiedAt: new Date().toISOString(), permissions: 'drwxr-xr-x', permissionMode: 0o755, uid: 1000, gid: 1000 },
        { name: '.config', path: `${directory.replace(/\/$/, '')}/.config`, kind: 'directory', size: 0, modifiedAt: new Date().toISOString(), permissions: 'drwx------', permissionMode: 0o700, uid: 1000, gid: 1000 },
        { name: 'README.md', path: `${directory.replace(/\/$/, '')}/README.md`, kind: 'file', size: 1842, modifiedAt: new Date().toISOString(), permissions: '-rw-r--r--', permissionMode: 0o644, uid: 1000, gid: 1000 },
      ],
    }
  }
  return invoke<RemoteDirectoryListing>('list_remote_directory', { sessionId, path, cursor })
}

export async function createRemoteDirectory(sessionId: string, parentPath: string, name: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('create_remote_directory', { sessionId, parentPath, name })
}

export async function renameRemoteEntry(sessionId: string, path: string, newName: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('rename_remote_entry', { sessionId, path, newName })
}

export async function deleteRemoteEntries(sessionId: string, paths: string[], recursive: boolean): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('delete_remote_entries', { sessionId, paths, recursive })
}

export async function changeRemotePermissions(sessionId: string, paths: string[], mode: number, recursive: boolean): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('change_remote_permissions', { sessionId, paths, mode, recursive })
}

export async function createRemoteSymlink(sessionId: string, parentPath: string, name: string, targetPath: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('create_remote_symlink', { sessionId, parentPath, name, targetPath })
}

export async function changeRemoteOwnership(
  sessionId: string,
  paths: string[],
  uid: number | undefined,
  gid: number | undefined,
  recursive: boolean,
): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('change_remote_ownership', { sessionId, paths, uid: uid ?? null, gid: gid ?? null, recursive })
}

export async function startTransfer(
  sessionId: string,
  direction: TransferDirection,
  sources: string[],
  targetDirectory: string,
  conflictPolicy: TransferConflictPolicy,
  bandwidthLimitKbps = 0,
): Promise<TransferTask> {
  if (!isTauriRuntime()) throw new Error('浏览器预览不支持真实文件传输')
  return invoke<TransferTask>('start_transfer', {
    sessionId,
    direction,
    sources,
    targetDirectory,
    conflictPolicy,
    bandwidthLimitKbps,
  })
}

export async function pauseTransfer(sessionId: string, taskId: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('pause_transfer', { sessionId, taskId })
}

export async function resumeTransfer(sessionId: string, taskId: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('resume_transfer', { sessionId, taskId })
}

export async function pauseAllTransfers(sessionId: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('pause_all_transfers', { sessionId })
}

export async function resumeAllTransfers(sessionId: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('resume_all_transfers', { sessionId })
}

export async function setTransferBandwidthLimit(sessionId: string, taskId: string, bandwidthLimitKbps: number): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('set_transfer_bandwidth_limit', { sessionId, taskId, bandwidthLimitKbps })
}

export async function setTransferConcurrency(maxConcurrency: number): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('set_transfer_concurrency', { maxConcurrency })
}

export async function respondTransferConflict(response: TransferConflictResponse): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('respond_transfer_conflict', { response })
}

export async function cancelTransfer(sessionId: string, taskId: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('cancel_transfer', { sessionId, taskId })
}

export async function listTransferTasks(sessionId: string): Promise<TransferTask[]> {
  if (!isTauriRuntime()) return []
  return invoke<TransferTask[]>('list_transfer_tasks', { sessionId })
}

export async function clearCompletedTransfers(sessionId: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('clear_completed_transfers', { sessionId })
}

export async function listenToTransferProgress(handler: TransferHandler): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => undefined
  return listen<TransferProgressPayload>('transfer-progress', (event) => handler(event.payload))
}

export async function listenToTransferConflict(handler: TransferConflictHandler): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => undefined
  return listen<TransferConflictPromptPayload>('transfer-conflict', (event) => handler(event.payload))
}

export async function listLocalDirectory(path?: string): Promise<LocalDirectoryListing> {
  if (!isTauriRuntime()) {
    const current = path ?? 'C:\\Users\\TerminalT\\Downloads'
    return {
      path: current,
      parentPath: current ? 'C:\\Users\\TerminalT' : undefined,
      truncated: false,
      entries: [
        { name: 'releases', path: `${current}\\releases`, kind: 'directory', size: 0, modifiedAt: new Date().toISOString() },
        { name: 'deploy.tar.gz', path: `${current}\\deploy.tar.gz`, kind: 'file', size: 2048576, modifiedAt: new Date().toISOString() },
      ],
    }
  }
  return invoke<LocalDirectoryListing>('list_local_directory', { path: path ?? null })
}

export async function createLocalDirectory(parentPath: string, name: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('create_local_directory', { parentPath, name })
}

const previewBookmarksKey = 'terminalt-preview-sftp-bookmarks-v1'

export async function listSftpBookmarks(connectionId?: string): Promise<SftpBookmark[]> {
  if (!isTauriRuntime()) {
    try {
      const items = JSON.parse(localStorage.getItem(previewBookmarksKey) ?? '[]') as SftpBookmark[]
      return connectionId ? items.filter((b) => !b.connectionId || b.connectionId === connectionId) : items
    } catch {
      return []
    }
  }
  return invoke<SftpBookmark[]>('list_sftp_bookmarks', { connectionId: connectionId ?? null })
}

export async function saveSftpBookmark(request: SaveSftpBookmarkRequest): Promise<SftpBookmark> {
  if (!isTauriRuntime()) {
    const items = await listSftpBookmarks()
    const created: SftpBookmark = {
      id: request.id ?? crypto.randomUUID(),
      label: request.label,
      path: request.path,
      connectionId: request.connectionId,
      createdAt: new Date().toISOString(),
    }
    const next = [created, ...items.filter((item) => item.id !== created.id)]
    localStorage.setItem(previewBookmarksKey, JSON.stringify(next))
    return created
  }
  return invoke<SftpBookmark>('save_sftp_bookmark', { request })
}

export async function deleteSftpBookmark(bookmarkId: string): Promise<void> {
  if (!isTauriRuntime()) {
    const items = await listSftpBookmarks()
    localStorage.setItem(previewBookmarksKey, JSON.stringify(items.filter((item) => item.id !== bookmarkId)))
    return
  }
  await invoke('delete_sftp_bookmark', { bookmarkId })
}

export async function openRemoteInExternalEditor(sessionId: string, remotePath: string): Promise<RemoteWatchEntry> {
  if (!isTauriRuntime()) {
    return {
      watchId: crypto.randomUUID(),
      sessionId,
      remotePath,
      localPath: 'C:\\Temp\\preview-remote-edit.txt',
      status: 'watching',
      message: '浏览器预览模式模拟外部监听',
    }
  }
  return invoke<RemoteWatchEntry>('open_remote_in_external_editor', { sessionId, remotePath })
}

export async function listRemoteWatches(sessionId?: string): Promise<RemoteWatchEntry[]> {
  if (!isTauriRuntime()) return []
  return invoke<RemoteWatchEntry[]>('list_remote_watches', { sessionId: sessionId ?? null })
}

export async function resolveRemoteWatchConflict(watchId: string, action: RemoteWatchConflictAction): Promise<RemoteWatchEntry> {
  if (!isTauriRuntime()) throw new Error('浏览器预览不支持外部编辑冲突处理')
  return invoke<RemoteWatchEntry>('resolve_remote_watch_conflict', { watchId, action })
}

export async function closeRemoteWatch(watchId: string): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('close_remote_watch', { watchId })
}

export async function listenToRemoteWatchStatus(handler: RemoteWatchHandler): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => undefined
  return listen<RemoteWatchStatusPayload>('remote-watch-status', (event) => handler(event.payload))
}

export interface DetachedSessionTransfer {
  paneId: string
  sessionId: string
  title: string
  backend: SessionBackendKind
  status: SessionStatus
  startedAt: string
  reconnectSourceJson: unknown
}

export interface DetachTabRequest {
  tabJson: unknown
  title: string
  sessions: DetachedSessionTransfer[]
}

export interface DetachedWindowInfo {
  label: string
  title: string
  sessionCount: number
}

export interface MergeTabRequest {
  windowLabel: string
  tabJson: unknown
  sessions: DetachedSessionTransfer[]
}

export interface TrayActionPayload {
  kind: string
  targetId?: string
}

const previewSerialProfilesKey = 'terminalt-preview-serial-profiles-v1'

export async function listSerialPorts(): Promise<SerialPortInfo[]> {
  if (!isTauriRuntime()) {
    return [{ portName: 'COM3', description: 'Preview USB-Serial Port', devicePath: '\\Device\\Serial0' }]
  }
  return invoke<SerialPortInfo[]>('list_serial_ports')
}

export async function listSerialProfiles(): Promise<SerialProfileSnapshot> {
  if (!isTauriRuntime()) {
    try {
      const parsed = JSON.parse(localStorage.getItem(previewSerialProfilesKey) ?? 'null') as SerialProfileSnapshot | null
      return parsed ?? { schemaVersion: 1, profiles: [] }
    } catch {
      return { schemaVersion: 1, profiles: [] }
    }
  }
  return invoke<SerialProfileSnapshot>('list_serial_profiles')
}

export async function saveSerialProfile(request: SaveSerialProfileRequest): Promise<SerialProfile> {
  if (!isTauriRuntime()) {
    const current = await listSerialProfiles()
    const now = new Date().toISOString()
    const id = request.id ?? crypto.randomUUID()
    const existing = current.profiles.find((p) => p.id === id)
    const saved: SerialProfile = {
      id,
      name: request.name.trim(),
      portName: request.portName.trim().toUpperCase(),
      baudRate: request.baudRate,
      dataBits: request.dataBits,
      stopBits: request.stopBits,
      parity: request.parity,
      flowControl: request.flowControl,
      createdAt: existing?.createdAt ?? now,
      updatedAt: now,
    }
    const next: SerialProfileSnapshot = {
      schemaVersion: 1,
      profiles: [...current.profiles.filter((p) => p.id !== id), saved],
    }
    localStorage.setItem(previewSerialProfilesKey, JSON.stringify(next))
    return saved
  }
  return invoke<SerialProfile>('save_serial_profile', { request })
}

export async function deleteSerialProfile(profileId: string): Promise<void> {
  if (!isTauriRuntime()) {
    const current = await listSerialProfiles()
    localStorage.setItem(
      previewSerialProfilesKey,
      JSON.stringify({ schemaVersion: 1, profiles: current.profiles.filter((p) => p.id !== profileId) }),
    )
    return
  }
  await invoke('delete_serial_profile', { profileId })
}

export async function startSerialSession(request: StartSerialSessionRequest): Promise<SessionState> {
  if (!isTauriRuntime()) {
    const id = crypto.randomUUID()
    const title = request.title?.trim() || `${request.portName.toUpperCase()} (${request.baudRate})`
    const session: SessionState = {
      id,
      title,
      status: 'connected',
      startedAt: new Date().toISOString(),
      backend: 'serial',
    }
    window.setTimeout(() => {
      emitBrowserOutput(id, `\r\nTerminalT Serial Preview [${request.portName.toUpperCase()} @ ${request.baudRate}]\r\n> `)
    }, 30)
    return session
  }
  return invoke<SessionState>('start_serial_session', { request })
}

export async function detectContainerTargets(): Promise<ContainerDiscoveryResult> {
  if (!isTauriRuntime()) {
    return {
      dockerAvailable: false,
      dockerError: '浏览器预览模式无法探测本地 Docker',
      kubernetesAvailable: false,
      kubernetesError: '浏览器预览模式无法探测本地 kubectl',
      targets: [],
    }
  }
  return invoke<ContainerDiscoveryResult>('detect_container_targets')
}

export async function startContainerSession(request: StartContainerSessionRequest): Promise<SessionState> {
  if (!isTauriRuntime()) {
    const id = crypto.randomUUID()
    const title = request.title?.trim() || `${request.runtime}: ${request.targetId}`
    const session: SessionState = {
      id,
      title,
      status: 'connected',
      startedAt: new Date().toISOString(),
      backend: 'localPty',
    }
    window.setTimeout(() => {
      emitBrowserOutput(id, `\r\nTerminalT Container Preview [${title} -> ${request.shell}]\r\n# `)
    }, 30)
    return session
  }
  return invoke<SessionState>('start_container_session', { request })
}

export async function detachWorkspaceTab(request: DetachTabRequest): Promise<DetachedWindowInfo> {
  if (!isTauriRuntime()) {
    return { label: `detached-preview`, title: request.title, sessionCount: request.sessions.length }
  }
  return invoke<DetachedWindowInfo>('detach_workspace_tab', { request })
}

export async function takeDetachedTabPayload(windowLabel: string): Promise<DetachTabRequest | null> {
  if (!isTauriRuntime()) return null
  return invoke<DetachTabRequest | null>('take_detached_tab_payload', { windowLabel })
}

export async function mergeDetachedTab(request: MergeTabRequest): Promise<void> {
  if (!isTauriRuntime()) return
  await invoke('merge_detached_tab', { request })
}

export async function listDetachedWindows(): Promise<DetachedWindowInfo[]> {
  if (!isTauriRuntime()) return []
  return invoke<DetachedWindowInfo[]>('list_detached_windows')
}

export async function toggleFullscreen(windowLabel?: string): Promise<boolean> {
  if (!isTauriRuntime()) {
    if (!document.fullscreenElement) {
      await document.documentElement.requestFullscreen?.().catch(() => undefined)
      return true
    }
    await document.exitFullscreen?.().catch(() => undefined)
    return false
  }
  return invoke<boolean>('toggle_fullscreen', { windowLabel: windowLabel ?? null })
}

export async function getFullscreen(windowLabel?: string): Promise<boolean> {
  if (!isTauriRuntime()) return Boolean(document.fullscreenElement)
  return invoke<boolean>('get_fullscreen', { windowLabel: windowLabel ?? null })
}

export async function listenToWorkspaceMergeTab(handler: (payload: MergeTabRequest) => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => undefined
  return listen<MergeTabRequest>('workspace-merge-tab', (event) => handler(event.payload))
}

export async function listenToTrayAction(handler: (payload: TrayActionPayload) => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => undefined
  return listen<TrayActionPayload>('tray-action', (event) => handler(event.payload))
}

export function normalizeCommandError(error: unknown): AppCommandError {
  if (typeof error === 'object' && error !== null && 'code' in error && 'message' in error) {
    const candidate = error as Partial<AppCommandError>
    const code = String(candidate.code)
    return {
      code,
      category: candidate.category ?? 'unknown',
      message: localizeErrorMessage(code, String(candidate.message)),
      technicalDetails: candidate.technicalDetails,
      retryable: candidate.retryable ?? false,
    }
  }

  return {
    code: 'APP-UNKNOWN',
    category: 'unknown',
    message: getCurrentLocale() === 'en-US' ? 'Operation could not be completed.' : '操作未能完成',
    technicalDetails: error instanceof Error ? error.message : String(error),
    retryable: false,
  }
}
