import { afterEach, describe, expect, it } from 'vitest'
import { setLocale } from './i18n'
import { normalizeCommandError } from './ipc'

describe('normalizeCommandError', () => {
  afterEach(() => {
    setLocale('zh-CN')
  })

  it('preserves the stable backend error contract', () => {
    const error = normalizeCommandError({
      code: 'SESSION-NOT-FOUND',
      category: 'session',
      message: '会话不存在或已经关闭',
      technicalDetails: 'missing session',
      retryable: false,
    })

    expect(error).toEqual({
      code: 'SESSION-NOT-FOUND',
      category: 'session',
      message: '会话不存在或已经关闭',
      technicalDetails: 'missing session',
      retryable: false,
    })
  })

  it('localizes known backend error codes and unknown errors when locale is en-US', () => {
    setLocale('en-US')
    const error = normalizeCommandError({
      code: 'SERIAL-BUSY',
      category: 'serial',
      message: '串口 COM3 正被其他程序占用',
      technicalDetails: 'win32 error 5',
      retryable: true,
    })
    expect(error.message).toContain('serial port')
    expect(normalizeCommandError(new Error('socket closed'))).toEqual({
      code: 'APP-UNKNOWN',
      category: 'unknown',
      message: 'Operation could not be completed.',
      technicalDetails: 'socket closed',
      retryable: false,
    })
  })

  it('maps unknown failures without leaking arbitrary structure', () => {
    expect(normalizeCommandError(new Error('socket closed'))).toEqual({
      code: 'APP-UNKNOWN',
      category: 'unknown',
      message: '操作未能完成',
      technicalDetails: 'socket closed',
      retryable: false,
    })
  })
})
