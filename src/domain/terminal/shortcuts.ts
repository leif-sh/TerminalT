import type { AppLocale } from '../../lib/i18n'

export type ShortcutAction =
  | 'commandPalette'
  | 'closePane'
  | 'cycleTab'
  | 'splitHorizontal'
  | 'splitVertical'
  | 'focusPrevPane'
  | 'focusNextPane'
  | 'toggleSftp'
  | 'toggleOperations'
  | 'toggleZoomPane'
  | 'toggleFullscreen'

export type ShortcutBindings = Record<ShortcutAction, string>

export interface ShortcutActionMeta {
  action: ShortcutAction
  label: string
  hint: string
}

export const SHORTCUT_ACTION_META: readonly ShortcutActionMeta[] = [
  { action: 'commandPalette', label: '全局命令面板', hint: '快速检索连接、标签、快速命令与工作区操作' },
  { action: 'closePane', label: '关闭当前窗格', hint: '关闭当前聚焦的终端窗格或标签' },
  { action: 'cycleTab', label: '切换下一个标签', hint: '在已打开的工作区标签间循环切换' },
  { action: 'splitHorizontal', label: '向右拆分窗格', hint: '横向拆出一个新的终端窗格' },
  { action: 'splitVertical', label: '向下拆分窗格', hint: '纵向拆出一个新的终端窗格' },
  { action: 'focusPrevPane', label: '聚焦上一个窗格', hint: '按顺序切换到前一个分屏窗格' },
  { action: 'focusNextPane', label: '聚焦下一个窗格', hint: '按顺序切换到后一个分屏窗格' },
  { action: 'toggleSftp', label: '切换文件面板', hint: '展开或收起当前活动会话的 SFTP 文件面板' },
  { action: 'toggleOperations', label: '切换运维面板', hint: '展开或收起快速命令、广播与服务器监控面板' },
  { action: 'toggleZoomPane', label: '最大化/还原当前窗格', hint: '临时全尺寸聚焦当前窗格，保持同标签其余会话不断开' },
  { action: 'toggleFullscreen', label: '切换专注全屏模式', hint: '隐藏窗口边框以全屏专注终端操作（亦可使用 F11）' },
]

const SHORTCUT_ACTION_META_EN: readonly ShortcutActionMeta[] = [
  { action: 'commandPalette', label: 'Command Palette', hint: 'Search hosts, tabs, quick commands, and workspace actions' },
  { action: 'closePane', label: 'Close Active Pane', hint: 'Close the focused terminal pane or tab' },
  { action: 'cycleTab', label: 'Next Tab', hint: 'Cycle through open workspace tabs' },
  { action: 'splitHorizontal', label: 'Split Right', hint: 'Split the active pane horizontally' },
  { action: 'splitVertical', label: 'Split Down', hint: 'Split the active pane vertically' },
  { action: 'focusPrevPane', label: 'Focus Previous Pane', hint: 'Move focus to the previous split pane' },
  { action: 'focusNextPane', label: 'Focus Next Pane', hint: 'Move focus to the next split pane' },
  { action: 'toggleSftp', label: 'Toggle Files Panel', hint: 'Show or hide the SFTP panel for the active SSH session' },
  { action: 'toggleOperations', label: 'Toggle Ops Panel', hint: 'Show or hide quick commands, monitoring, and batch tools' },
  { action: 'toggleZoomPane', label: 'Zoom / Restore Pane', hint: 'Temporarily maximize the active pane without closing siblings' },
  { action: 'toggleFullscreen', label: 'Toggle Fullscreen Focus', hint: 'Toggle fullscreen focus mode (also bound to F11)' },
]

export function getShortcutActionMeta(locale: AppLocale): readonly ShortcutActionMeta[] {
  return locale === 'en-US' ? SHORTCUT_ACTION_META_EN : SHORTCUT_ACTION_META
}

export const defaultShortcutBindings: ShortcutBindings = {
  commandPalette: 'Ctrl+K',
  closePane: 'Ctrl+Shift+W',
  cycleTab: 'Ctrl+Tab',
  splitHorizontal: 'Ctrl+Shift+E',
  splitVertical: 'Ctrl+Shift+D',
  focusPrevPane: 'Ctrl+Alt+ArrowLeft',
  focusNextPane: 'Ctrl+Alt+ArrowRight',
  toggleSftp: 'Ctrl+Shift+F',
  toggleOperations: 'Ctrl+Shift+O',
  toggleZoomPane: 'Ctrl+Shift+Z',
  toggleFullscreen: 'Ctrl+Alt+F',
}

export const RESERVED_SHELL_SHORTCUTS = new Set([
  'Ctrl+C',
  'Ctrl+D',
  'Ctrl+Z',
  'Ctrl+W',
  'Ctrl+L',
  'Ctrl+R',
])

export interface ShortcutValidationError {
  code: 'SHORTCUT-INVALID' | 'SHORTCUT-RESERVED-KEY' | 'SHORTCUT-CONFLICT'
  action: ShortcutAction
  message: string
}

const KEY_ALIASES: Record<string, string> = {
  tab: 'Tab',
  enter: 'Enter',
  return: 'Enter',
  escape: 'Escape',
  esc: 'Escape',
  space: 'Space',
  arrowup: 'ArrowUp',
  up: 'ArrowUp',
  arrowdown: 'ArrowDown',
  down: 'ArrowDown',
  arrowleft: 'ArrowLeft',
  left: 'ArrowLeft',
  arrowright: 'ArrowRight',
  right: 'ArrowRight',
  backspace: 'Backspace',
  delete: 'Delete',
  del: 'Delete',
  insert: 'Insert',
  ins: 'Insert',
  home: 'Home',
  end: 'End',
  pageup: 'PageUp',
  pagedown: 'PageDown',
}

function normalizeMainKey(token: string): string | undefined {
  const trimmed = token.trim()
  if (!trimmed || trimmed === '+') return undefined
  const lower = trimmed.toLowerCase()
  if (lower in KEY_ALIASES) return KEY_ALIASES[lower]
  if (/^f([1-9]|1[0-2])$/.test(lower)) return lower.toUpperCase()
  if (trimmed.length === 1 && !/\s/.test(trimmed) && trimmed.charCodeAt(0) >= 32) {
    return trimmed.toUpperCase()
  }
  return undefined
}

export function normalizeShortcut(raw: unknown): string | undefined {
  if (typeof raw !== 'string') return undefined
  const trimmed = raw.trim()
  if (!trimmed || trimmed.length > 40) return undefined
  let ctrl = false
  let alt = false
  let shift = false
  let mainKey: string | undefined
  for (const part of trimmed.split('+')) {
    const token = part.trim()
    if (!token) return undefined
    const lower = token.toLowerCase()
    if (lower === 'ctrl' || lower === 'control') {
      ctrl = true
    } else if (lower === 'alt') {
      alt = true
    } else if (lower === 'shift') {
      shift = true
    } else if (mainKey !== undefined) {
      return undefined
    } else {
      mainKey = normalizeMainKey(token)
      if (!mainKey) return undefined
    }
  }
  if ((!ctrl && !alt) || !mainKey) return undefined
  const parts: string[] = []
  if (ctrl) parts.push('Ctrl')
  if (alt) parts.push('Alt')
  if (shift) parts.push('Shift')
  parts.push(mainKey)
  return parts.join('+')
}

export function formatKeyboardEventToShortcut(
  event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey'>,
): string | undefined {
  if (event.metaKey || (!event.ctrlKey && !event.altKey)) return undefined
  if (['Control', 'Alt', 'Shift', 'Meta', 'OS', 'Dead', 'Process'].includes(event.key)) {
    return undefined
  }
  const rawKey = event.key === ' ' ? 'Space' : event.key
  const normalizedKey = normalizeMainKey(rawKey)
  if (!normalizedKey) return undefined
  const parts: string[] = []
  if (event.ctrlKey) parts.push('Ctrl')
  if (event.altKey) parts.push('Alt')
  if (event.shiftKey) parts.push('Shift')
  parts.push(normalizedKey)
  return parts.join('+')
}

export function matchesShortcut(
  event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey'>,
  binding: string,
): boolean {
  const formatted = formatKeyboardEventToShortcut(event)
  const normalizedBinding = normalizeShortcut(binding)
  return Boolean(formatted && normalizedBinding && formatted === normalizedBinding)
}

export function validateShortcutBindings(bindings: ShortcutBindings): ShortcutValidationError | undefined {
  const seen = new Map<string, ShortcutAction>()
  for (const meta of SHORTCUT_ACTION_META) {
    const canonical = normalizeShortcut(bindings[meta.action])
    if (!canonical) {
      return {
        code: 'SHORTCUT-INVALID',
        action: meta.action,
        message: `${meta.label}的快捷键格式无效，需包含 Ctrl 或 Alt 修饰键及主键位`,
      }
    }
    if (RESERVED_SHELL_SHORTCUTS.has(canonical)) {
      return {
        code: 'SHORTCUT-RESERVED-KEY',
        action: meta.action,
        message: `${canonical} 为终端常用控制键，不能绑定为「${meta.label}」`,
      }
    }
    const existing = seen.get(canonical)
    if (existing) {
      return {
        code: 'SHORTCUT-CONFLICT',
        action: meta.action,
        message: `快捷键 ${canonical} 存在冲突，请为不同操作分配唯一键位`,
      }
    }
    seen.set(canonical, meta.action)
  }
  return undefined
}

export function normalizeShortcutBindings(value: unknown): ShortcutBindings {
  if (!value || typeof value !== 'object') return { ...defaultShortcutBindings }
  const input = value as Partial<Record<ShortcutAction, unknown>>
  const next: ShortcutBindings = { ...defaultShortcutBindings }
  for (const meta of SHORTCUT_ACTION_META) {
    const canonical = normalizeShortcut(input[meta.action])
    if (canonical && !RESERVED_SHELL_SHORTCUTS.has(canonical)) {
      next[meta.action] = canonical
    }
  }
  if (validateShortcutBindings(next)) {
    return { ...defaultShortcutBindings }
  }
  return next
}
