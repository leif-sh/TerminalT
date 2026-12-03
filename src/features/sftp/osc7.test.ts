import { describe, expect, it } from 'vitest'
import { parseOsc7Path } from './osc7'

describe('OSC 7 CWD parser', () => {
  it('parses valid file URIs including percent-encoded UTF-8 paths and dot segments', () => {
    expect(parseOsc7Path('file://prod-01/srv/app')).toBe('/srv/app')
    expect(parseOsc7Path('file:///var/log/nginx/')).toBe('/var/log/nginx')
    expect(parseOsc7Path('file://host/%E6%97%A5%E5%BF%97%202026/sub/../final')).toBe('/日志 2026/final')
    expect(parseOsc7Path('file://host/../../../../etc')).toBe('/etc')
    expect(parseOsc7Path('file://localhost/')).toBe('/')
  })

  it('rejects non-file schemes, control chars, backslashes, and malformed encodings', () => {
    expect(parseOsc7Path('')).toBeUndefined()
    expect(parseOsc7Path('https://example.com/srv')).toBeUndefined()
    expect(parseOsc7Path('file://host')).toBeUndefined()
    expect(parseOsc7Path('file://host/tmp/%00evil')).toBeUndefined()
    expect(parseOsc7Path('file://host/tmp/a\nb')).toBeUndefined()
    expect(parseOsc7Path('file://host/tmp\\evil')).toBeUndefined()
    expect(parseOsc7Path('file://host/%ZZ')).toBeUndefined()
    expect(parseOsc7Path(`file://host/${'a'.repeat(5000)}`)).toBeUndefined()
  })
})
