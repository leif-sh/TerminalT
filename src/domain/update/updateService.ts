import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

export type UpdateState = 'idle' | 'checking' | 'available' | 'downloading' | 'ready' | 'installing' | 'failed'

export interface UpdateCandidate {
  currentVersion: string
  version: string
  date?: string
  notes?: string
  schemaMigration: boolean
}

export interface UpdateProgress {
  downloadedBytes: number
  totalBytes?: number
}

export interface UpdateRuntimeSummary {
  sessions: number
  transfers: number
  tunnels: number
}

export interface UpdateError {
  code: 'UPDATE-CHECK-FAILED' | 'UPDATE-MANIFEST-INVALID' | 'UPDATE-NOT-SUPPORTED' | 'UPDATE-DOWNLOAD-FAILED' | 'UPDATE-SIGNATURE-INVALID' | 'UPDATE-HASH-MISMATCH' | 'UPDATE-INSTALL-FAILED' | 'UPDATE-MIGRATION-FAILED'
  message: string
  technicalDetails?: string
}

const VERSION_PATTERN = /^(\d+)\.(\d+)\.(\d+)-(\d+)$/
export function compareTerminalVersions(left: string, right: string): number {
  const leftParts = parseVersion(left)
  const rightParts = parseVersion(right)
  for (let index = 0; index < leftParts.length; index += 1) {
    const difference = leftParts[index] - rightParts[index]
    if (difference !== 0) return Math.sign(difference)
  }
  return 0
}

export class UpdateSession {
  async check(): Promise<UpdateCandidate | null> {
    if (!('__TAURI_INTERNALS__' in window)) throw updateError('UPDATE-NOT-SUPPORTED', '浏览器预览不支持应用更新')
    try {
      return await invoke<UpdateCandidate | null>('check_for_update')
    } catch (cause) {
      throw mapUpdaterError(cause, 'check')
    }
  }

  async download(onProgress: (progress: UpdateProgress) => void): Promise<void> {
    const unlisten = await listen<UpdateProgress>('update-download-progress', ({ payload }) => onProgress(payload))
    try {
      await invoke('download_update')
    } catch (cause) {
      if (isUpdateError(cause)) throw cause
      throw mapUpdaterError(cause, 'download')
    } finally {
      unlisten()
    }
  }

  async install(): Promise<void> {
    try {
      await invoke('install_update')
    } catch (cause) {
      throw mapUpdaterError(cause, 'install')
    }
  }

  async cancel(): Promise<void> {
    await invoke('cancel_update')
  }

  async close(): Promise<void> {
    if ('__TAURI_INTERNALS__' in window) await invoke('cancel_update')
  }
}

export async function updateRuntimeSummary(): Promise<UpdateRuntimeSummary> {
  if (!('__TAURI_INTERNALS__' in window)) return { sessions: 0, transfers: 0, tunnels: 0 }
  return invoke<UpdateRuntimeSummary>('update_runtime_summary')
}

export function mapUpdaterError(cause: unknown, phase: 'check' | 'download' | 'install'): UpdateError {
  if (isUpdateError(cause)) return cause
  if (cause && typeof cause === 'object' && 'code' in cause && String(cause.code).startsWith('UPDATE-')) {
    const backend = cause as { code: UpdateError['code']; message?: string; technicalDetails?: string }
    return updateError(backend.code, backend.message ?? '更新操作失败', backend.technicalDetails)
  }
  const details = cause instanceof Error ? cause.message : String(cause)
  const normalized = details.toLowerCase()
  if (/signature|minisign|public key|base64/.test(normalized)) {
    return updateError('UPDATE-SIGNATURE-INVALID', '更新签名无效，已阻止安装', details)
  }
  if (/hash|checksum|sha-?256/.test(normalized)) {
    return updateError('UPDATE-HASH-MISMATCH', '更新包校验和不一致，已阻止安装', details)
  }
  if (/unsupported|does not have any endpoints|not supported/.test(normalized)) {
    return updateError('UPDATE-NOT-SUPPORTED', '当前构建未配置安全更新', details)
  }
  if (phase === 'check' && /json|manifest|release|platform|target|semver|version/.test(normalized)) {
    return updateError('UPDATE-MANIFEST-INVALID', '更新清单无效', details)
  }
  if (phase === 'download') return updateError('UPDATE-DOWNLOAD-FAILED', '更新包下载失败，当前版本未受影响', details)
  if (phase === 'install') return updateError('UPDATE-INSTALL-FAILED', '安装交接失败，可继续使用当前版本', details)
  return updateError('UPDATE-CHECK-FAILED', '无法检查更新，请稍后重试', details)
}

function parseVersion(version: string): number[] {
  const match = VERSION_PATTERN.exec(version)
  if (!match) throw updateError('UPDATE-MANIFEST-INVALID', `版本 ${version} 不符合 MAJOR.MINOR.PATCH-N`)
  return match.slice(1).map(Number)
}

function updateError(code: UpdateError['code'], message: string, technicalDetails?: string): UpdateError {
  return { code, message, technicalDetails }
}

function isUpdateError(value: unknown): value is UpdateError {
  return Boolean(value && typeof value === 'object' && 'code' in value && String((value as UpdateError).code).startsWith('UPDATE-'))
}
