export interface QuickCommandParameter {
  key: string
  label: string
  required: boolean
  secret: boolean
  defaultValue?: string
}

export interface QuickCommand {
  id: string
  groupId: string
  name: string
  command: string
  description?: string
  parameters: QuickCommandParameter[]
  connectionIds?: string[]
  connectionGroupIds?: string[]
  updatedAt: string
}

export interface QuickCommandGroup {
  id: string
  name: string
}

export interface QuickCommandSnapshot {
  schemaVersion: number
  groups: QuickCommandGroup[]
  commands: QuickCommand[]
}

export interface QuickCommandTransferSummary {
  groups: number
  commands: number
  path: string
}

export interface CommandRenderResult {
  text: string
  secretValues: string[]
}

export interface MetricSystemInfo {
  hostname?: string
  osName?: string
  kernel?: string
  arch?: string
  ipAddresses: string[]
  cpuCores?: number
}

export interface MetricCpu {
  totalPercent: number
  corePercents: number[]
  userPercent?: number
  systemPercent?: number
  iowaitPercent?: number
  sampleMode: string
}

export interface MetricDisk {
  mountPoint: string
  filesystem: string
  totalBytes: number
  usedBytes: number
  availableBytes: number
  usagePercent: number
}

export interface MetricDiskIo {
  readBytesPerSec: number
  writeBytesPerSec: number
  totalReadBytes: number
  totalWriteBytes: number
}

export interface MetricNetworkInterface {
  name: string
  rxBytesPerSec: number
  txBytesPerSec: number
  totalRxBytes: number
  totalTxBytes: number
}

export interface ServerMetricsSnapshot {
  sessionId: string
  capturedAt: string
  platform: string
  uptimeSeconds?: number
  load?: [number, number, number]
  memory?: { total: number; used: number; available: number }
  system?: MetricSystemInfo
  cpu?: MetricCpu
  disks: MetricDisk[]
  diskIo?: MetricDiskIo
  networks: MetricNetworkInterface[]
}

export type ProcessSignal = 'TERM' | 'KILL' | 'HUP' | 'INT'

export interface RemoteProcessEntry {
  pid: number
  ppid?: number
  user: string
  cpuPercent: number
  memoryPercent: number
  rssBytes: number
  state: string
  command: string
  args: string
}

export interface RemoteProcessList {
  sessionId: string
  capturedAt: string
  totalCount: number
  processes: RemoteProcessEntry[]
}

export type SessionLogFormat = 'plain-text' | 'asciinema-cast'

export interface StartSessionLogRequest {
  sessionId: string
  format: SessionLogFormat
  path: string
  stripAnsi?: boolean
  columns?: number
  rows?: number
  title?: string
}

export interface SessionLogStatus {
  sessionId: string
  format: SessionLogFormat
  path: string
  active: boolean
  stripAnsi: boolean
  startedAt: string
  bytesWritten: number
  eventCount: number
  droppedChunks: number
}

export interface ScrollbackExportSummary {
  path: string
  bytesWritten: number
  lineCount: number
}

export interface CastRecordingHeader {
  version: number
  width: number
  height: number
  timestamp?: number
  title?: string
}

export interface CastRecordingEvent {
  time: number
  kind: string
  data: string
}

export interface CastRecordingData {
  path: string
  header: CastRecordingHeader
  durationSeconds: number
  events: CastRecordingEvent[]
}

export type RemoteExecStatus =
  | 'succeeded'
  | 'failed'
  | 'timed-out'
  | 'disconnected'
  | 'unsupported'
  | 'cancelled'

export interface BatchExecRequest {
  operationId: string
  sessionIds: string[]
  command: string
  timeoutSeconds?: number
  maxOutputBytes?: number
}

export interface RemoteExecHostResult {
  sessionId: string
  status: RemoteExecStatus
  exitCode?: number
  stdout: string
  stderr: string
  truncated: boolean
  durationMs: number
  errorCode?: string
  errorMessage?: string
}

export interface BatchExecResult {
  operationId: string
  total: number
  succeeded: number
  failed: number
  durationMs: number
  results: RemoteExecHostResult[]
}

export interface RemoteTextFile {
  path: string
  content: string
  size: number
  totalSize: number
  truncated: boolean
  readOnly: boolean
  lineEnding: 'lf' | 'crlf' | 'mixed'
  encoding: 'utf-8' | 'utf-8-bom'
  modifiedAt?: string
  permissionMode?: number
  version: string
}

export function renderQuickCommand(command: QuickCommand, values: Record<string, string>): CommandRenderResult {
  const declared = new Map(command.parameters.map((parameter) => [parameter.key, parameter]))
  const secretValues: string[] = []
  const text = command.command.replace(/\$\{([^}]+)\}/g, (_, key: string) => {
    const parameter = declared.get(key)
    if (!parameter) throw operationError('QUICK-COMMAND-TEMPLATE-INVALID', `未声明参数：${key}`)
    const value = values[key] ?? parameter.defaultValue ?? ''
    if (parameter.required && !value) throw operationError('QUICK-COMMAND-PARAMETER-MISSING', `请填写“${parameter.label}”`)
    if (parameter.secret && value) secretValues.push(value)
    return value
  })
  return { text, secretValues }
}

export function parseParameters(command: string, prior: QuickCommandParameter[] = []): QuickCommandParameter[] {
  const priorByKey = new Map(prior.map((item) => [item.key, item]))
  const keys = [...command.matchAll(/\$\{([A-Za-z0-9_]+)\}/g)].map((match) => match[1])
  const unmatchedTemplate = command.replace(/\$\{[A-Za-z0-9_]+\}/g, '').includes('${')
  if (unmatchedTemplate) {
    throw operationError('QUICK-COMMAND-TEMPLATE-INVALID', '参数只支持 ${name}，不支持表达式或命令替换')
  }
  return [...new Set(keys)].map((key) => priorByKey.get(key) ?? { key, label: key, required: true, secret: false })
}

export function filterQuickCommandsForHost(
  commands: QuickCommand[],
  connectionId?: string,
  connectionGroupId?: string,
): QuickCommand[] {
  return commands.filter((command) => {
    const connScopes = command.connectionIds ?? []
    const groupScopes = command.connectionGroupIds ?? []
    if (connScopes.length === 0 && groupScopes.length === 0) return true
    if (connectionId && connScopes.includes(connectionId)) return true
    if (connectionGroupId && groupScopes.includes(connectionGroupId)) return true
    return false
  })
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB']
  let value = bytes
  let idx = 0
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024
    idx += 1
  }
  return `${idx === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[idx]}`
}

export function formatByteRate(bytesPerSec: number): string {
  return `${formatBytes(Math.max(0, bytesPerSec))}/s`
}

export function formatUptime(seconds?: number): string {
  if (seconds === undefined || !Number.isFinite(seconds) || seconds < 0) return '未知'
  const total = Math.floor(seconds)
  const days = Math.floor(total / 86_400)
  const hours = Math.floor((total % 86_400) / 3600)
  const minutes = Math.floor((total % 3600) / 60)
  if (days > 0) return `${days}天 ${hours}小时`
  if (hours > 0) return `${hours}小时 ${minutes}分`
  return `${minutes}分钟`
}

function operationError(code: string, message: string): Error & { code: string } {
  return Object.assign(new Error(message), { code })
}
