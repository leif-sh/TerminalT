import { describe, expect, it } from 'vitest'
import {
  compileHighlightRules,
  findHighlightMatches,
  normalizeSixDigitHex,
  validateHighlightRule,
} from './highlights'

describe('terminal highlight rules', () => {
  it('normalizes 6-digit hex colors and rejects short or 8-digit hex', () => {
    expect(normalizeSixDigitHex('#FB7185')).toBe('#fb7185')
    expect(normalizeSixDigitHex('#fff')).toBeUndefined()
    expect(normalizeSixDigitHex('#11223344')).toBeUndefined()
  })

  it('validates regex syntax and required color fields', () => {
    expect(validateHighlightRule({
      name: 'Errors',
      pattern: 'ERROR|FATAL',
      isRegex: true,
      foreground: '#fb7185',
    })).toBeUndefined()

    expect(validateHighlightRule({
      name: 'Broken',
      pattern: '[unclosed',
      isRegex: true,
      foreground: '#fb7185',
    })).toMatch(/正则/)

    expect(validateHighlightRule({
      name: 'NoColor',
      pattern: 'WARN',
      isRegex: false,
    })).toMatch(/前景色或背景色/)
  })

  it('matches regex and literal rules safely without infinite loops on zero-length matches', () => {
    const compiled = compileHighlightRules([
      {
        id: 'err',
        name: 'Error',
        pattern: 'ERROR|FATAL',
        isRegex: true,
        caseSensitive: false,
        foreground: '#fb7185',
        enabled: true,
      },
      {
        id: 'zero',
        name: 'ZeroLength',
        pattern: '^|a*',
        isRegex: true,
        caseSensitive: true,
        foreground: '#32d7a8',
        enabled: true,
      },
      {
        id: 'bad',
        name: 'Bad',
        pattern: '[',
        isRegex: true,
        caseSensitive: false,
        foreground: '#ffffff',
        enabled: true,
      },
    ])

    expect(compiled.map((r) => r.id)).toEqual(['err', 'zero'])
    const matches = findHighlightMatches('2026 error: connection fatal', compiled)
    expect(matches.filter((m) => m.ruleId === 'err')).toEqual([
      { ruleId: 'err', start: 5, length: 5, foreground: '#fb7185', background: undefined },
      { ruleId: 'err', start: 23, length: 5, foreground: '#fb7185', background: undefined },
    ])
  })
})
