import type { SessionStatus, TerminalSize } from '../session/types'
import type { TunnelProfile } from '../tunnel/types'

export type AuthType = 'password' | 'privateKey' | 'keyboardInteractive' | 'agent'

export interface AuthenticationPromptPayload {
  operationId: string
  promptId: string
  connectionTitle: string
  target: string
  name: string
  instructions: string
  prompts: Array<{ id: string; text: string; echo: boolean }>
}

export interface AuthenticationPromptResponse {
  operationId: string
  promptId: string
  answers: Array<{ id: string; value: string }>
}

export interface AgentIdentityInfo {
  fingerprintSha256: string
  algorithm: string
  comment: string
  isCertificate?: boolean
  isHardwareKey?: boolean
}

export type ProxyType = 'http' | 'socks5'
export type EnvironmentTag = 'prod' | 'staging' | 'dev' | 'test'
export type TerminalEncoding = 'utf-8' | 'gbk' | 'gb18030'
export type SshAlgorithmPolicy = 'strict' | 'compatible'

export interface SendEnvEntry {
  name: string
  value: string
}

export interface IdentityProfile {
  id: string
  name: string
  username: string
  authType: AuthType
  credentialRef?: string
  privateKeyPath?: string
  certificatePath?: string
  agentKeyFingerprint?: string
  note?: string
  createdAt: string
  updatedAt: string
}

export interface SaveIdentityRequest {
  id?: string
  name: string
  username: string
  authType: AuthType
  secret?: string
  rememberCredential: boolean
  privateKeyPath?: string
  certificatePath?: string
  agentKeyFingerprint?: string
  note?: string
}

export type SshKeyAlgorithm = 'ed25519' | 'rsa2048' | 'rsa4096'

export interface GenerateSshKeyRequest {
  algorithm: SshKeyAlgorithm
  comment?: string
  passphrase?: string
  outputPath: string
  overwrite?: boolean
}

export interface GeneratedSshKeyInfo {
  privateKeyPath: string
  publicKeyPath: string
  algorithm: string
  fingerprintSha256: string
  publicKeyOpenssh: string
  encrypted: boolean
}

export interface DeployPublicKeyRequest {
  sessionId: string
  publicKeyPath?: string
  publicKeyOpenssh?: string
}

export interface DeployPublicKeyResult {
  remotePath: string
  fingerprintSha256: string
  alreadyPresent: boolean
}

export type SshConfigImportConflictPolicy = 'skip' | 'overwrite' | 'rename'

export interface SshConfigImportWarning {
  code: string
  line: number
  hostAlias?: string
  message: string
}

export interface SshConfigImportTunnel {
  name: string
  kind: 'local' | 'remote' | 'dynamic'
  bindHost: string
  bindPort: number
  targetHost?: string
  targetPort?: number
  nonLoopback: boolean
}

export interface SshConfigImportEntry {
  alias: string
  host: string
  port: number
  username: string
  authType: AuthType
  privateKeyPath?: string
  identityFileMissing: boolean
  jumpHostAliases: string[]
  forwardAgent: boolean
  compression: boolean
  timeoutSeconds: number
  startupCommand?: string
  sendEnv: SendEnvEntry[]
  tunnels: SshConfigImportTunnel[]
  conflictsWithConnectionId?: string
  conflictsWithName?: string
}

export interface SshConfigImportPreview {
  sourcePath: string
  entries: SshConfigImportEntry[]
  warnings: SshConfigImportWarning[]
}

export interface CommitSshConfigImportRequest {
  sourcePath?: string
  selectedAliases: string[]
  targetGroupId: string
  conflictPolicy: SshConfigImportConflictPolicy
  allowRiskyForwardAgent: boolean
  allowNonLoopbackTunnels: boolean
}

export interface SshConfigImportResult {
  importedConnections: number
  overwrittenConnections: number
  skippedConnections: number
  importedTunnels: number
  warnings: SshConfigImportWarning[]
}

export const ENVIRONMENT_TAG_META: Record<EnvironmentTag, { label: string; shortLabel: string; color: string }> = {
  prod: { label: '生产环境', shortLabel: '生产', color: '#fb7185' },
  staging: { label: '预发环境', shortLabel: '预发', color: '#fbbf24' },
  dev: { label: '开发环境', shortLabel: '开发', color: '#32d7a8' },
  test: { label: '测试环境', shortLabel: '测试', color: '#5f8cff' },
}

export interface ProxyRequest {
  proxyType: ProxyType
  host: string
  port: number
  username?: string
  password?: string
}

export interface ProxyProfile {
  proxyType: ProxyType
  host: string
  port: number
  username?: string
  credentialRef?: string
}

export interface ConnectionDraft {
  id?: string
  name: string
  host: string
  port: number
  username: string
  authType: AuthType
  password: string
  privateKeyPath: string
  certificatePath: string
  privateKeyPassphrase: string
  agentKeyFingerprint: string
  identityId?: string
  timeoutSeconds: number
  environmentTag?: EnvironmentTag
  tags: string[]
  favorite: boolean
  forwardAgent: boolean
  startupCommand: string
  termType: string
  sendEnv: SendEnvEntry[]
  encoding: TerminalEncoding
  compression: boolean
  algorithmPolicy: SshAlgorithmPolicy
  groupId: string
  note: string
  rememberCredential: boolean
  proxyEnabled: boolean
  proxyType: ProxyType
  proxyHost: string
  proxyPort: number
  proxyUsername: string
  proxyPassword: string
  rememberProxyCredential: boolean
  jumpHostIds: string[]
}

export interface ConnectionRequest extends TerminalSize {
  name: string
  host: string
  port: number
  username: string
  authType: AuthType
  password: string
  privateKeyPath: string
  certificatePath?: string
  privateKeyPassphrase: string
  agentKeyFingerprint?: string
  timeoutSeconds: number
  keepaliveEnabled: boolean
  keepaliveSeconds: number
  forwardAgent?: boolean
  startupCommand?: string
  termType?: string
  sendEnv?: SendEnvEntry[]
  encoding?: TerminalEncoding
  compression?: boolean
  algorithmPolicy?: SshAlgorithmPolicy
  proxy?: ProxyRequest
}

export interface ConnectionGroup {
  id: string
  name: string
  parentGroupId?: string
  createdAt: string
  updatedAt: string
}

export interface ConnectionProfile {
  id: string
  name: string
  host: string
  port: number
  username: string
  authType: AuthType
  credentialRef?: string
  privateKeyPath?: string
  certificatePath?: string
  agentKeyFingerprint?: string
  identityId?: string
  proxy?: ProxyProfile
  jumpHostIds?: string[]
  environmentTag?: EnvironmentTag
  tags?: string[]
  favorite?: boolean
  forwardAgent?: boolean
  startupCommand?: string
  termType?: string
  sendEnv?: SendEnvEntry[]
  encoding?: TerminalEncoding
  compression?: boolean
  algorithmPolicy?: SshAlgorithmPolicy
  groupId: string
  note?: string
  timeoutSeconds: number
  lastConnectedAt?: string
  createdAt: string
  updatedAt: string
}

export interface RecentTarget {
  displayTarget: string
  lastUsedAt: string
}

export interface StoredHostKeyRecord {
  host: string
  port: number
  algorithm: string
  fingerprintSha256: string
  publicKey: string
  trustedAt: string
}

export interface ConnectionAssetSnapshot {
  schemaVersion: number
  defaultGroupId: string
  groups: ConnectionGroup[]
  connections: ConnectionProfile[]
  recentTargets: RecentTarget[]
  tunnels?: TunnelProfile[]
  identities?: IdentityProfile[]
}

export interface AssetTransferSummary {
  connections: number
  groups: number
  identities?: number
  duplicateNames: number
  regeneratedIds: number
  path: string
}

export interface SaveConnectionRequest {
  id?: string
  name: string
  host: string
  port: number
  username: string
  authType: AuthType
  secret?: string
  rememberCredential: boolean
  privateKeyPath?: string
  certificatePath?: string
  agentKeyFingerprint?: string
  identityId?: string
  proxy?: ProxyRequest & { rememberCredential: boolean }
  jumpHostIds: string[]
  environmentTag?: EnvironmentTag
  tags?: string[]
  favorite?: boolean
  forwardAgent?: boolean
  startupCommand?: string
  termType?: string
  sendEnv?: SendEnvEntry[]
  encoding?: TerminalEncoding
  compression?: boolean
  algorithmPolicy?: SshAlgorithmPolicy
  groupId: string
  note?: string
  timeoutSeconds: number
}

export type HostKeyStatus = 'trusted' | 'unknown' | 'changed'
export type HostKeyAction = 'useTrusted' | 'trustNew' | 'replaceChanged'

export interface HostKeyInspection {
  host: string
  port: number
  algorithm: string
  fingerprintSha256: string
  status: HostKeyStatus
  previousFingerprintSha256?: string
}

export interface HostKeyApproval {
  fingerprintSha256: string
  action: HostKeyAction
}

export interface ConnectionTestResult {
  elapsedMillis: number
  hostKey: HostKeyInspection
}

export interface ConnectionProgressPayload {
  operationId: string
  status: SessionStatus
  message: string
}

export interface ConnectionFormErrors {
  name?: string
  host?: string
  port?: string
  username?: string
  password?: string
  privateKeyPath?: string
  privateKeyPassphrase?: string
  timeoutSeconds?: string
  termType?: string
  startupCommand?: string
  sendEnv?: string
  note?: string
  proxyHost?: string
  proxyPort?: string
  proxyUsername?: string
  proxyPassword?: string
}

export const initialConnectionDraft: ConnectionDraft = {
  name: '',
  host: '',
  port: 22,
  username: '',
  authType: 'password',
  password: '',
  privateKeyPath: '',
  certificatePath: '',
  privateKeyPassphrase: '',
  agentKeyFingerprint: '',
  identityId: undefined,
  timeoutSeconds: 15,
  environmentTag: undefined,
  tags: [],
  favorite: false,
  forwardAgent: false,
  startupCommand: '',
  termType: 'xterm-256color',
  sendEnv: [],
  encoding: 'utf-8',
  compression: false,
  algorithmPolicy: 'strict',
  groupId: 'default',
  note: '',
  rememberCredential: false,
  proxyEnabled: false,
  proxyType: 'http',
  proxyHost: '',
  proxyPort: 8080,
  proxyUsername: '',
  proxyPassword: '',
  rememberProxyCredential: false,
  jumpHostIds: [],
}

const TERM_TYPE_REGEX = /^[A-Za-z0-9._+-]{1,64}$/
const ENV_NAME_REGEX = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/

export function validateConnectionDraft(
  draft: ConnectionDraft,
  hasStoredCredential = false,
  hasStoredProxyCredential = false,
): ConnectionFormErrors {
  const errors: ConnectionFormErrors = {}
  const name = draft.name.trim() || draft.host.trim()
  if (name.length < 1 || name.length > 64) errors.name = '连接名称长度必须为 1～64 个字符'
  if (!draft.host.trim()) errors.host = '请输入 IPv4、IPv6 或域名'
  if (!Number.isInteger(draft.port) || draft.port < 1 || draft.port > 65535) errors.port = '端口必须为 1～65535'
  if (!draft.identityId) {
    if (!draft.username.trim() || draft.username.trim().length > 128) errors.username = '用户名长度必须为 1～128 个字符'
    if (draft.authType === 'password' && !draft.password && !hasStoredCredential) errors.password = '请输入密码'
    if (draft.authType === 'privateKey' && !draft.privateKeyPath) errors.privateKeyPath = '请选择私钥文件'
  }
  if (!Number.isInteger(draft.timeoutSeconds) || draft.timeoutSeconds < 5 || draft.timeoutSeconds > 60) errors.timeoutSeconds = '连接超时必须为 5～60 秒'
  const term = draft.termType.trim()
  if (term && !TERM_TYPE_REGEX.test(term)) errors.termType = 'TERM 类型仅支持 1～64 个 ASCII 字母、数字或 . _ + -'
  if (draft.startupCommand.trim().length > 2048 || draft.startupCommand.includes('\0')) errors.startupCommand = '启动命令长度不能超过 2048 个字符'
  if (draft.sendEnv.length > 32) {
    errors.sendEnv = '环境变量数量不能超过 32 个'
  } else if (draft.sendEnv.some((entry) => !ENV_NAME_REGEX.test(entry.name.trim()) || entry.value.length > 512 || /[\r\n\0]/.test(entry.value))) {
    errors.sendEnv = '存在无效的环境变量名称或值'
  }
  if (draft.note.length > 500) errors.note = '备注不能超过 500 个字符'
  if (draft.proxyEnabled) {
    if (!draft.proxyHost.trim()) errors.proxyHost = '请输入代理主机地址'
    if (!Number.isInteger(draft.proxyPort) || draft.proxyPort < 1 || draft.proxyPort > 65535) errors.proxyPort = '代理端口必须为 1～65535'
    if (draft.proxyUsername.length > 255) errors.proxyUsername = '代理用户名不能超过 255 个字符'
    if (draft.rememberProxyCredential && draft.proxyUsername && !draft.proxyPassword && !hasStoredProxyCredential) errors.proxyPassword = '请输入需要保存的代理密码'
  }
  return errors
}

export function toConnectionRequest(
  draft: ConnectionDraft,
  size: TerminalSize = { columns: 80, rows: 24 },
  keepalive = { enabled: true, seconds: 30 },
): ConnectionRequest {
  return {
    name: draft.name.trim() || draft.host.trim(),
    host: draft.host.trim(),
    port: draft.port,
    username: draft.username.trim(),
    authType: draft.authType,
    password: draft.password,
    privateKeyPath: draft.privateKeyPath,
    certificatePath: draft.authType === 'privateKey' ? draft.certificatePath.trim() || undefined : undefined,
    privateKeyPassphrase: draft.privateKeyPassphrase,
    agentKeyFingerprint: draft.authType === 'agent' ? draft.agentKeyFingerprint || undefined : undefined,
    timeoutSeconds: draft.timeoutSeconds,
    keepaliveEnabled: keepalive.enabled,
    keepaliveSeconds: keepalive.seconds,
    forwardAgent: draft.forwardAgent,
    startupCommand: draft.startupCommand.trim() || undefined,
    termType: draft.termType.trim() || 'xterm-256color',
    sendEnv: draft.sendEnv
      .filter((entry) => entry.name.trim().length > 0)
      .map((entry) => ({ name: entry.name.trim(), value: entry.value })),
    encoding: draft.encoding,
    compression: draft.compression,
    algorithmPolicy: draft.algorithmPolicy,
    proxy: draft.proxyEnabled ? {
      proxyType: draft.proxyType,
      host: draft.proxyHost.trim(),
      port: draft.proxyPort,
      username: draft.proxyUsername.trim() || undefined,
      password: draft.proxyPassword || undefined,
    } : undefined,
    ...size,
  }
}

export function draftFromProfile(profile: ConnectionProfile): ConnectionDraft {
  return {
    ...initialConnectionDraft,
    id: profile.id,
    name: profile.name,
    host: profile.host,
    port: profile.port,
    username: profile.username,
    authType: profile.authType,
    privateKeyPath: profile.privateKeyPath ?? '',
    certificatePath: profile.certificatePath ?? '',
    agentKeyFingerprint: profile.agentKeyFingerprint ?? '',
    identityId: profile.identityId,
    groupId: profile.groupId,
    note: profile.note ?? '',
    timeoutSeconds: profile.timeoutSeconds,
    rememberCredential: Boolean(profile.credentialRef),
    proxyEnabled: Boolean(profile.proxy),
    proxyType: profile.proxy?.proxyType ?? 'http',
    proxyHost: profile.proxy?.host ?? '',
    proxyPort: profile.proxy?.port ?? 8080,
    proxyUsername: profile.proxy?.username ?? '',
    rememberProxyCredential: Boolean(profile.proxy?.credentialRef),
    jumpHostIds: profile.jumpHostIds ?? [],
    environmentTag: profile.environmentTag,
    tags: profile.tags ?? [],
    favorite: Boolean(profile.favorite),
    forwardAgent: Boolean(profile.forwardAgent),
    startupCommand: profile.startupCommand ?? '',
    termType: profile.termType ?? 'xterm-256color',
    sendEnv: profile.sendEnv ?? [],
    encoding: profile.encoding ?? 'utf-8',
    compression: Boolean(profile.compression),
    algorithmPolicy: profile.algorithmPolicy ?? 'strict',
  }
}

export function toSaveConnectionRequest(draft: ConnectionDraft): SaveConnectionRequest {
  const usesIdentity = Boolean(draft.identityId)
  return {
    id: draft.id,
    name: draft.name.trim() || draft.host.trim(),
    host: draft.host.trim(),
    port: draft.port,
    username: draft.username.trim(),
    authType: draft.authType,
    secret: usesIdentity
      ? undefined
      : draft.authType === 'password'
        ? draft.password || undefined
        : draft.authType === 'privateKey'
          ? draft.privateKeyPassphrase || undefined
          : undefined,
    rememberCredential: !usesIdentity && ['password', 'privateKey'].includes(draft.authType) && draft.rememberCredential,
    privateKeyPath: !usesIdentity && draft.authType === 'privateKey' ? draft.privateKeyPath : undefined,
    certificatePath: !usesIdentity && draft.authType === 'privateKey' ? draft.certificatePath.trim() || undefined : undefined,
    agentKeyFingerprint: !usesIdentity && draft.authType === 'agent' ? draft.agentKeyFingerprint || undefined : undefined,
    identityId: draft.identityId || undefined,
    proxy: draft.proxyEnabled ? {
      proxyType: draft.proxyType,
      host: draft.proxyHost.trim(),
      port: draft.proxyPort,
      username: draft.proxyUsername.trim() || undefined,
      password: draft.proxyPassword || undefined,
      rememberCredential: draft.rememberProxyCredential,
    } : undefined,
    jumpHostIds: draft.jumpHostIds,
    environmentTag: draft.environmentTag,
    tags: draft.tags.map((tag) => tag.trim()).filter(Boolean),
    favorite: draft.favorite,
    forwardAgent: draft.forwardAgent,
    startupCommand: draft.startupCommand.trim() || undefined,
    termType: draft.termType.trim() || 'xterm-256color',
    sendEnv: draft.sendEnv
      .filter((entry) => entry.name.trim().length > 0)
      .map((entry) => ({ name: entry.name.trim(), value: entry.value })),
    encoding: draft.encoding,
    compression: draft.compression,
    algorithmPolicy: draft.algorithmPolicy,
    groupId: draft.groupId,
    note: draft.note.trim() || undefined,
    timeoutSeconds: draft.timeoutSeconds,
  }
}

export function toReconnectDraft(source: ConnectionDraft | ConnectionRequest): ConnectionDraft {
  return {
    ...initialConnectionDraft,
    ...source,
    certificatePath: source.certificatePath ?? '',
    startupCommand: source.startupCommand ?? '',
    termType: source.termType ?? 'xterm-256color',
    sendEnv: source.sendEnv ?? [],
    encoding: source.encoding ?? 'utf-8',
    compression: Boolean(source.compression),
    algorithmPolicy: source.algorithmPolicy ?? 'strict',
    forwardAgent: Boolean(source.forwardAgent),
    password: '',
    privateKeyPassphrase: '',
    rememberCredential: 'rememberCredential' in source ? source.rememberCredential : false,
  }
}

export function parseQuickTarget(value: string): Pick<ConnectionDraft, 'host' | 'port' | 'username'> {
  const input = value.trim()
  const at = input.indexOf('@')
  if (at <= 0 || at !== input.lastIndexOf('@')) throw new Error('格式应为 user@host 或 user@host:port')
  const username = input.slice(0, at)
  const target = input.slice(at + 1)
  if (!target) throw new Error('请输入主机地址')
  if (target.startsWith('[')) {
    const match = target.match(/^\[([^\]]+)](?::(\d+))?$/)
    if (!match) throw new Error('IPv6 请使用 user@[地址]:port 格式')
    const port = match[2] ? Number(match[2]) : 22
    if (port < 1 || port > 65535) throw new Error('端口必须为 1～65535')
    return { username, host: match[1], port }
  }
  const parts = target.split(':')
  if (parts.length > 2) throw new Error('IPv6 地址必须使用方括号')
  const port = parts[1] ? Number(parts[1]) : 22
  if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error('端口必须为 1～65535')
  return { username, host: parts[0], port }
}

export interface GroupTreeNode {
  group: ConnectionGroup
  depth: number
  children: GroupTreeNode[]
}

export function buildGroupTree(groups: ConnectionGroup[]): GroupTreeNode[] {
  const byId = new Map(groups.map((group) => [group.id, group]))
  const childrenMap = new Map<string, ConnectionGroup[]>()
  const roots: ConnectionGroup[] = []

  for (const group of groups) {
    const parentId = group.parentGroupId && group.parentGroupId !== group.id && byId.has(group.parentGroupId)
      ? group.parentGroupId
      : undefined
    if (!parentId) {
      roots.push(group)
    } else {
      const list = childrenMap.get(parentId) ?? []
      list.push(group)
      childrenMap.set(parentId, list)
    }
  }

  const visited = new Set<string>()
  const buildNode = (group: ConnectionGroup, depth: number): GroupTreeNode => {
    visited.add(group.id)
    const rawChildren = childrenMap.get(group.id) ?? []
    const children: GroupTreeNode[] = []
    for (const child of rawChildren) {
      if (!visited.has(child.id) && depth < 8) {
        children.push(buildNode(child, depth + 1))
      }
    }
    return { group, depth, children }
  }

  const tree = roots.map((root) => buildNode(root, 0))
  for (const group of groups) {
    if (!visited.has(group.id)) {
      tree.push(buildNode(group, 0))
    }
  }
  return tree
}

export function flattenGroupOptions(
  groups: ConnectionGroup[],
  excludeSubtreeOfId?: string,
): Array<{ id: string; label: string; depth: number }> {
  const excluded = excludeSubtreeOfId ? getDescendantGroupIds(groups, excludeSubtreeOfId) : new Set<string>()
  const result: Array<{ id: string; label: string; depth: number }> = []
  const walk = (nodes: GroupTreeNode[], trail: string[]) => {
    for (const node of nodes) {
      if (excluded.has(node.group.id)) continue
      const nextTrail = [...trail, node.group.name]
      result.push({ id: node.group.id, label: nextTrail.join(' / '), depth: node.depth })
      walk(node.children, nextTrail)
    }
  }
  walk(buildGroupTree(groups), [])
  return result
}

export function getDescendantGroupIds(groups: ConnectionGroup[], rootId: string): Set<string> {
  const result = new Set<string>([rootId])
  let added = true
  while (added) {
    added = false
    for (const group of groups) {
      if (group.parentGroupId && result.has(group.parentGroupId) && !result.has(group.id)) {
        result.add(group.id)
        added = true
      }
    }
  }
  return result
}

export function filterConnections(profiles: ConnectionProfile[], query: string): ConnectionProfile[] {
  const normalized = query.trim().toLocaleLowerCase()
  if (!normalized) return profiles
  return profiles.filter((profile) => {
    if (normalized === 'fav' || normalized === 'favorite' || normalized === '★') {
      return Boolean(profile.favorite)
    }
    if (normalized.startsWith('#') && normalized.length > 1) {
      const tagNeedle = normalized.slice(1)
      return (profile.tags ?? []).some((tag) => tag.toLocaleLowerCase().includes(tagNeedle))
    }
    return [
      profile.name,
      profile.host,
      profile.username,
      profile.note ?? '',
      ...(profile.tags ?? []),
    ].some((value) => value.toLocaleLowerCase().includes(normalized))
  })
}
