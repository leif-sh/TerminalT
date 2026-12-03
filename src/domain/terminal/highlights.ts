import type { IBufferLine } from '@xterm/xterm'
import type { TerminalHighlightRule } from './settings'

export interface CompiledHighlightRule {
  id: string
  regex: RegExp
  foreground?: string
  background?: string
}

export interface HighlightMatch {
  ruleId: string
  start: number
  length: number
  foreground?: string
  background?: string
}

const SIX_DIGIT_HEX_RE = /^#[0-9a-fA-F]{6}$/
const MAX_MATCHES_PER_LINE = 32

export function normalizeSixDigitHex(value: unknown): string | undefined {
  if (typeof value !== 'string') return undefined
  const trimmed = value.trim()
  return SIX_DIGIT_HEX_RE.test(trimmed) ? trimmed.toLowerCase() : undefined
}

export function validateHighlightRule(rule: Partial<TerminalHighlightRule>): string | undefined {
  const name = typeof rule.name === 'string' ? rule.name.trim() : ''
  if (!name || name.length > 64) return '规则名称长度必须为 1～64 个字符'
  const pattern = typeof rule.pattern === 'string' ? rule.pattern : ''
  if (!pattern || pattern.length > 256 || /[\0\r\n]/.test(pattern)) {
    return '匹配模式不能为空且不能超过 256 个字符'
  }
  if (rule.isRegex) {
    try {
      // eslint-disable-next-line no-new
      new RegExp(pattern, rule.caseSensitive ? 'g' : 'gi')
    } catch {
      return '正则表达式语法无效'
    }
  }
  const fg = normalizeSixDigitHex(rule.foreground)
  const bg = normalizeSixDigitHex(rule.background)
  if (!fg && !bg) return '请至少配置前景色或背景色（#RRGGBB）'
  return undefined
}

export function normalizeHighlightRules(value: unknown): TerminalHighlightRule[] {
  if (!Array.isArray(value)) return []
  const seen = new Set<string>()
  const result: TerminalHighlightRule[] = []
  for (const item of value) {
    if (!item || typeof item !== 'object') continue
    const raw = item as Partial<TerminalHighlightRule>
    const id = typeof raw.id === 'string' ? raw.id.trim() : ''
    if (!id || id.length > 64 || seen.has(id)) continue
    const fg = normalizeSixDigitHex(raw.foreground)
    const bg = normalizeSixDigitHex(raw.background)
    const candidate: TerminalHighlightRule = {
      id,
      name: typeof raw.name === 'string' ? raw.name.trim().slice(0, 64) : '',
      pattern: typeof raw.pattern === 'string' ? raw.pattern.slice(0, 256) : '',
      isRegex: Boolean(raw.isRegex),
      caseSensitive: Boolean(raw.caseSensitive),
      foreground: fg,
      background: bg,
      enabled: raw.enabled !== false,
    }
    if (validateHighlightRule(candidate)) continue
    seen.add(id)
    result.push(candidate)
    if (result.length >= 50) break
  }
  return result
}

export function compileHighlightRules(rules: TerminalHighlightRule[]): CompiledHighlightRule[] {
  const compiled: CompiledHighlightRule[] = []
  for (const rule of rules) {
    if (!rule.enabled || !rule.pattern) continue
    const fg = normalizeSixDigitHex(rule.foreground)
    const bg = normalizeSixDigitHex(rule.background)
    if (!fg && !bg) continue
    const source = rule.isRegex ? rule.pattern : escapeRegexLiteral(rule.pattern)
    const flags = rule.caseSensitive ? 'g' : 'gi'
    try {
      const regex = new RegExp(source, flags)
      compiled.push({ id: rule.id, regex, foreground: fg, background: bg })
    } catch {
      // Ignore malformed user regex cleanly without crashing terminal rendering
    }
  }
  return compiled
}

export function findHighlightMatches(
  text: string,
  rules: CompiledHighlightRule[],
): HighlightMatch[] {
  if (!text || rules.length === 0) return []
  const matches: HighlightMatch[] = []
  for (const rule of rules) {
    rule.regex.lastIndex = 0
    let match: RegExpExecArray | null
    while ((match = rule.regex.exec(text)) !== null) {
      if (match[0].length === 0) {
        if (rule.regex.lastIndex >= text.length) break
        rule.regex.lastIndex += 1
        continue
      }
      matches.push({
        ruleId: rule.id,
        start: match.index,
        length: match[0].length,
        foreground: rule.foreground,
        background: rule.background,
      })
      if (matches.length >= MAX_MATCHES_PER_LINE) return matches
    }
  }
  return matches
}

export function mapRangeToTerminalColumns(
  line: IBufferLine,
  startCharIndex: number,
  charLength: number,
): { x: number; width: number } | undefined {
  let cursorChar = 0
  let startCol = -1
  let endCol = -1
  const targetEnd = startCharIndex + charLength

  for (let col = 0; col < line.length; col += 1) {
    const cell = line.getCell(col)
    if (!cell) continue
    const width = cell.getWidth()
    if (width === 0) continue
    const chars = cell.getChars() || ' '
    const nextChar = cursorChar + chars.length
    if (startCol === -1 && nextChar > startCharIndex) {
      startCol = col
    }
    if (startCol !== -1 && nextChar >= targetEnd) {
      endCol = col + width
      break
    }
    cursorChar = nextChar
  }

  if (startCol === -1 || endCol <= startCol) return undefined
  return { x: startCol, width: endCol - startCol }
}

function escapeRegexLiteral(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}
