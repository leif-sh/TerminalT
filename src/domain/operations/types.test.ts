import { describe, expect, it } from 'vitest'
import {
  filterQuickCommandsForHost,
  formatByteRate,
  formatBytes,
  formatUptime,
  parseParameters,
  renderQuickCommand,
  type QuickCommand,
} from './types'

const command: QuickCommand = { id: '1', groupId: 'default', name: 'logs', command: 'tail -n ${lines} ${path}', parameters: [{ key: 'lines', label: '行数', required: true, secret: false, defaultValue: '50' }, { key: 'path', label: '路径', required: true, secret: false }], updatedAt: '' }
describe('quick command templates', () => {
  it('renders unicode and defaults without evaluating expressions', () => expect(renderQuickCommand(command, { path: '/tmp/中文.log' }).text).toBe('tail -n 50 /tmp/中文.log'))
  it('rejects missing values and malformed or expression syntax', () => { expect(() => renderQuickCommand(command, {})).toThrow(/路径/); expect(() => parseParameters('echo ${x:-bad}')).toThrow(/不支持表达式/); expect(() => parseParameters('echo ${unfinished')).toThrow(/不支持表达式/) })
  it('returns secret values separately for in-memory redaction', () => { const secret = { ...command, command: 'curl -H ${token}', parameters: [{ key: 'token', label: '令牌', required: true, secret: true }] }; expect(renderQuickCommand(secret, { token: 'once-only' }).secretValues).toEqual(['once-only']) })
})

describe('quick command host filtering and formatting helpers', () => {
  it('filters commands by connection id and connection group id while keeping global commands', () => {
    const items: QuickCommand[] = [
      { ...command, id: 'global' },
      { ...command, id: 'conn-only', connectionIds: ['c1'] },
      { ...command, id: 'group-only', connectionGroupIds: ['g2'] },
    ]
    expect(filterQuickCommandsForHost(items, 'c1', 'g1').map((c) => c.id)).toEqual(['global', 'conn-only'])
    expect(filterQuickCommandsForHost(items, 'c9', 'g2').map((c) => c.id)).toEqual(['global', 'group-only'])
    expect(filterQuickCommandsForHost(items, undefined, undefined).map((c) => c.id)).toEqual(['global'])
  })

  it('formats byte sizes, transfer rates, and uptime concisely', () => {
    expect(formatBytes(0)).toBe('0 B')
    expect(formatBytes(1536)).toBe('1.5 KiB')
    expect(formatByteRate(2048)).toBe('2.0 KiB/s')
    expect(formatUptime(90_000)).toBe('1天 1小时')
    expect(formatUptime(3700)).toBe('1小时 1分')
  })
})
