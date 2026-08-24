import { describe, expect, it } from 'vitest'
import { compareTerminalVersions, mapUpdaterError } from './updateService'

describe('compareTerminalVersions', () => {
  it('compares the numeric release suffix instead of using lexical order', () => {
    expect(compareTerminalVersions('0.1.0-10', '0.1.0-9')).toBe(1)
    expect(compareTerminalVersions('1.0.0-1', '0.9.9-99')).toBe(1)
    expect(compareTerminalVersions('0.1.0-14', '0.1.0-14')).toBe(0)
  })

  it('rejects versions outside the project format', () => {
    expect(() => compareTerminalVersions('0.1.0', '0.1.0-1')).toThrow()
  })
})

describe('mapUpdaterError', () => {
  it('closes the install path for signature failures', () => {
    expect(mapUpdaterError(new Error('minisign signature verification failed'), 'download').code).toBe('UPDATE-SIGNATURE-INVALID')
  })

  it('keeps manifest and network failures distinguishable', () => {
    expect(mapUpdaterError(new Error('release JSON invalid'), 'check').code).toBe('UPDATE-MANIFEST-INVALID')
    expect(mapUpdaterError(new Error('request timed out'), 'check').code).toBe('UPDATE-CHECK-FAILED')
  })
})
