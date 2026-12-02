export type LocalShellKind = 'pwsh' | 'powershell' | 'cmd' | 'git-bash' | 'wsl' | 'custom'

export interface LocalEnvEntry {
  key: string
  value: string
}

export interface DetectedLocalShell {
  id: string
  name: string
  shellKind: LocalShellKind
  executable: string
  args: string[]
  available: boolean
}

export interface LocalTerminalProfile {
  id: string
  name: string
  shellKind: LocalShellKind
  executable: string
  args: string[]
  workingDirectory?: string
  env: LocalEnvEntry[]
  createdAt: string
  updatedAt: string
}

export interface LocalProfileSnapshot {
  schemaVersion: number
  defaultProfileId?: string
  profiles: LocalTerminalProfile[]
}

export interface SaveLocalProfileRequest {
  id?: string
  name: string
  shellKind: LocalShellKind
  executable: string
  args: string[]
  workingDirectory?: string
  env: LocalEnvEntry[]
}

export interface StartLocalSessionRequest {
  profileId?: string
  title?: string
  executable?: string
  args?: string[]
  workingDirectory?: string
  env?: LocalEnvEntry[]
  columns: number
  rows: number
}

export interface LocalLaunchTarget {
  id: string
  name: string
  shellKind: LocalShellKind
  source: 'detected' | 'profile'
}

export function formatShellKindLabel(kind: LocalShellKind): string {
  switch (kind) {
    case 'pwsh':
      return 'PowerShell 7'
    case 'powershell':
      return 'Windows PowerShell'
    case 'cmd':
      return 'CMD'
    case 'git-bash':
      return 'Git Bash'
    case 'wsl':
      return 'WSL'
    case 'custom':
      return '自定义 Shell'
  }
}

export function formatShellKindBadge(kind: LocalShellKind): string {
  switch (kind) {
    case 'pwsh':
      return 'PWSH'
    case 'powershell':
      return 'PS'
    case 'cmd':
      return 'CMD'
    case 'git-bash':
      return 'BASH'
    case 'wsl':
      return 'WSL'
    case 'custom':
      return 'LOCAL'
  }
}

export function resolveDefaultLocalTarget(
  detected: readonly DetectedLocalShell[],
  snapshot?: LocalProfileSnapshot,
): LocalLaunchTarget | undefined {
  if (snapshot?.defaultProfileId) {
    const custom = snapshot.profiles.find((item) => item.id === snapshot.defaultProfileId)
    if (custom) {
      return { id: custom.id, name: custom.name, shellKind: custom.shellKind, source: 'profile' }
    }
    const matchedDetected = detected.find((item) => item.available && item.id === snapshot.defaultProfileId)
    if (matchedDetected) {
      return { id: matchedDetected.id, name: matchedDetected.name, shellKind: matchedDetected.shellKind, source: 'detected' }
    }
  }
  const preferred =
    detected.find((item) => item.available && item.shellKind === 'pwsh')
    ?? detected.find((item) => item.available && item.shellKind === 'powershell')
    ?? detected.find((item) => item.available)
  if (preferred) {
    return { id: preferred.id, name: preferred.name, shellKind: preferred.shellKind, source: 'detected' }
  }
  const firstCustom = snapshot?.profiles[0]
  return firstCustom
    ? { id: firstCustom.id, name: firstCustom.name, shellKind: firstCustom.shellKind, source: 'profile' }
    : undefined
}

export function validateLocalProfileDraft(draft: SaveLocalProfileRequest): string | undefined {
  const name = draft.name.trim()
  if (!name || name.length > 64) {
    return '本地终端名称长度必须为 1～64 个字符'
  }
  const executable = draft.executable.trim()
  if (!executable || executable.length > 1024 || /[\r\n\0]/.test(executable)) {
    return 'Shell 可执行文件路径无效'
  }
  if (draft.args.length > 32 || draft.args.some((arg) => arg.length > 1024 || /[\r\n\0]/.test(arg))) {
    return '启动参数数量或格式无效'
  }
  if (draft.workingDirectory && (draft.workingDirectory.length > 1024 || /[\r\n\0]/.test(draft.workingDirectory))) {
    return '工作目录路径无效'
  }
  const seenKeys = new Set<string>()
  for (const entry of draft.env) {
    const key = entry.key.trim()
    if (!key || key.length > 128 || /[=\s\0\r\n]/.test(key)) {
      return '环境变量名称不能为空或包含等号、空白、控制字符'
    }
    if (entry.value.length > 4096 || /[\0\r\n]/.test(entry.value)) {
      return `环境变量 ${key} 的值无效`
    }
    const lower = key.toLowerCase()
    if (seenKeys.has(lower)) {
      return `存在重复的环境变量名称：${key}`
    }
    seenKeys.add(lower)
  }
  return undefined
}
