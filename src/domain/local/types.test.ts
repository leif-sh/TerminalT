import { describe, expect, it } from 'vitest'
import {
  formatShellKindBadge,
  formatShellKindLabel,
  resolveDefaultLocalTarget,
  validateLocalProfileDraft,
  type DetectedLocalShell,
  type LocalProfileSnapshot,
} from './types'

const detected: DetectedLocalShell[] = [
  { id: 'detected-cmd', name: '命令提示符 (CMD)', shellKind: 'cmd', executable: 'cmd.exe', args: [], available: true },
  { id: 'detected-powershell', name: 'Windows PowerShell', shellKind: 'powershell', executable: 'powershell.exe', args: [], available: true },
  { id: 'detected-pwsh', name: 'PowerShell 7', shellKind: 'pwsh', executable: 'pwsh.exe', args: [], available: true },
]

describe('local terminal domain helpers', () => {
  it('resolves explicit custom or detected default profile before pwsh fallback', () => {
    const snapshot: LocalProfileSnapshot = {
      schemaVersion: 1,
      defaultProfileId: 'custom-1',
      profiles: [{
        id: 'custom-1',
        name: 'Work CMD',
        shellKind: 'cmd',
        executable: 'cmd.exe',
        args: ['/K'],
        env: [],
        createdAt: '2026-12-02T00:00:00.000Z',
        updatedAt: '2026-12-02T00:00:00.000Z',
      }],
    }
    expect(resolveDefaultLocalTarget(detected, snapshot)).toEqual({
      id: 'custom-1',
      name: 'Work CMD',
      shellKind: 'cmd',
      source: 'profile',
    })
    expect(resolveDefaultLocalTarget(detected, { schemaVersion: 1, defaultProfileId: 'detected-cmd', profiles: [] })).toEqual({
      id: 'detected-cmd',
      name: '命令提示符 (CMD)',
      shellKind: 'cmd',
      source: 'detected',
    })
    expect(resolveDefaultLocalTarget(detected)).toEqual({
      id: 'detected-pwsh',
      name: 'PowerShell 7',
      shellKind: 'pwsh',
      source: 'detected',
    })
  })

  it('validates local profile fields and duplicate env keys', () => {
    expect(validateLocalProfileDraft({
      name: '',
      shellKind: 'cmd',
      executable: 'cmd.exe',
      args: [],
      env: [],
    })).toMatch(/名称/)

    expect(validateLocalProfileDraft({
      name: 'Dup Env',
      shellKind: 'cmd',
      executable: 'cmd.exe',
      args: [],
      env: [{ key: 'FOO', value: '1' }, { key: 'foo', value: '2' }],
    })).toMatch(/重复/)

    expect(validateLocalProfileDraft({
      name: 'Valid',
      shellKind: 'git-bash',
      executable: 'C:\\Program Files\\Git\\bin\\bash.exe',
      args: ['--login', '-i'],
      env: [{ key: 'LANG', value: 'zh_CN.UTF-8' }],
    })).toBeUndefined()
  })

  it('formats shell labels and badges', () => {
    expect(formatShellKindLabel('git-bash')).toBe('Git Bash')
    expect(formatShellKindBadge('wsl')).toBe('WSL')
  })
})
