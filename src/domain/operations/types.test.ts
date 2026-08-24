import { describe, expect, it } from 'vitest'
import { parseParameters, renderQuickCommand, type QuickCommand } from './types'

const command: QuickCommand = { id: '1', groupId: 'default', name: 'logs', command: 'tail -n ${lines} ${path}', parameters: [{ key: 'lines', label: '行数', required: true, secret: false, defaultValue: '50' }, { key: 'path', label: '路径', required: true, secret: false }], updatedAt: '' }
describe('quick command templates', () => {
  it('renders unicode and defaults without evaluating expressions', () => expect(renderQuickCommand(command, { path: '/tmp/中文.log' }).text).toBe('tail -n 50 /tmp/中文.log'))
  it('rejects missing values and malformed or expression syntax', () => { expect(() => renderQuickCommand(command, {})).toThrow(/路径/); expect(() => parseParameters('echo ${x:-bad}')).toThrow(/不支持表达式/); expect(() => parseParameters('echo ${unfinished')).toThrow(/不支持表达式/) })
  it('returns secret values separately for in-memory redaction', () => { const secret = { ...command, command: 'curl -H ${token}', parameters: [{ key: 'token', label: '令牌', required: true, secret: true }] }; expect(renderQuickCommand(secret, { token: 'once-only' }).secretValues).toEqual(['once-only']) })
})
