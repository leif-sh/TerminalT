import type { ITerminalOptions, ITheme } from '@xterm/xterm'
import type { AppLocale } from '../../lib/i18n'
import { normalizeHighlightRules } from './highlights'
import { defaultShortcutBindings, normalizeShortcut, normalizeShortcutBindings, RESERVED_SHELL_SHORTCUTS, type ShortcutBindings } from './shortcuts'

export interface TerminalHighlightRule {
  id: string
  name: string
  pattern: string
  isRegex: boolean
  caseSensitive: boolean
  foreground?: string
  background?: string
  enabled: boolean
}

export type TerminalThemeName =
  | 'dark'
  | 'light'
  | 'tokyo-night'
  | 'one-dark'
  | 'solarized-dark'
  | 'dracula'

export type RightClickAction = 'menu' | 'paste'

export interface CustomTerminalTheme {
  background?: string
  foreground?: string
  cursor?: string
  selectionBackground?: string
}

export interface TerminalSettings {
  schemaVersion: number
  fontFamily: string
  fontSize: number
  lineHeight: number
  theme: TerminalThemeName
  cursorStyle: NonNullable<ITerminalOptions['cursorStyle']>
  cursorBlink: boolean
  scrollback: number
  copyOnSelect: boolean
  rightClickAction: RightClickAction
  middleClickPaste: boolean
  customTheme?: CustomTerminalTheme
  terminalPriorityShortcuts: boolean
  shortcuts: ShortcutBindings
  highlightRules: TerminalHighlightRule[]
  bellNotificationEnabled: boolean
  longTaskNotificationEnabled: boolean
  longTaskThresholdSeconds: number
  confirmCloseSession: boolean
  keepaliveEnabled: boolean
  keepaliveSeconds: number
  autoReconnectEnabled: boolean
  autoReconnectMaxAttempts: number
  autoReconnectBaseDelaySeconds: number
  connectionTimeoutSeconds: number
  defaultDownloadDirectory: string
  transferMaxConcurrency: number
  transferBandwidthLimitKbps: number
  externalEditorCommand: string
  language: AppLocale
  minimizeToTray: boolean
  globalHotkeyEnabled: boolean
  globalHotkey: string
  quakeModeEnabled: boolean
  checkUpdatesOnStartup: boolean
  lastUpdateCheckAt?: string
  lastUpdateCheckResult?: string
}

export const defaultTerminalSettings: TerminalSettings = {
  schemaVersion: 3,
  fontFamily: 'JetBrains Mono, Cascadia Code, Consolas, monospace',
  fontSize: 14,
  lineHeight: 1.2,
  theme: 'dark',
  cursorStyle: 'bar',
  cursorBlink: true,
  scrollback: 10_000,
  copyOnSelect: false,
  rightClickAction: 'menu',
  middleClickPaste: true,
  customTheme: undefined,
  terminalPriorityShortcuts: true,
  shortcuts: { ...defaultShortcutBindings },
  highlightRules: [],
  bellNotificationEnabled: true,
  longTaskNotificationEnabled: true,
  longTaskThresholdSeconds: 15,
  confirmCloseSession: true,
  keepaliveEnabled: true,
  keepaliveSeconds: 30,
  autoReconnectEnabled: false,
  autoReconnectMaxAttempts: 3,
  autoReconnectBaseDelaySeconds: 2,
  connectionTimeoutSeconds: 15,
  defaultDownloadDirectory: '',
  transferMaxConcurrency: 3,
  transferBandwidthLimitKbps: 0,
  externalEditorCommand: '',
  language: 'zh-CN',
  minimizeToTray: false,
  globalHotkeyEnabled: false,
  globalHotkey: 'Ctrl+Alt+T',
  quakeModeEnabled: false,
  checkUpdatesOnStartup: true,
}

export const terminalThemeOptions: ReadonlyArray<{ id: TerminalThemeName; label: string }> = [
  { id: 'dark', label: '深空蓝（默认）' },
  { id: 'light', label: '明亮浅色' },
  { id: 'tokyo-night', label: 'Tokyo Night' },
  { id: 'one-dark', label: 'One Dark' },
  { id: 'solarized-dark', label: 'Solarized Dark' },
  { id: 'dracula', label: 'Dracula' },
]

export const terminalThemes: Record<TerminalThemeName, ITheme> = {
  dark: {
    background: '#050b15', foreground: '#d9e5f5', cursor: '#5f8cff',
    selectionBackground: '#2458a866', black: '#07101d', brightBlack: '#56708f',
    blue: '#4f8cff', brightBlue: '#79a8ff', cyan: '#22d3ee', brightCyan: '#67e8f9',
    green: '#32d7a8', brightGreen: '#6ee7c6', magenta: '#8b5cf6', brightMagenta: '#a78bfa',
    red: '#fb7185', brightRed: '#fda4af', white: '#d9e5f5', brightWhite: '#f8fbff',
    yellow: '#fbbf24', brightYellow: '#fcd34d',
  },
  light: {
    background: '#f5f7fb', foreground: '#182337', cursor: '#245dcc',
    selectionBackground: '#8ab4f866', black: '#182337', brightBlack: '#607089',
    blue: '#245dcc', brightBlue: '#3977e6', cyan: '#087f8c', brightCyan: '#0e9aaa',
    green: '#087f5b', brightGreen: '#0b9b70', magenta: '#7048b8', brightMagenta: '#875bd0',
    red: '#c9364f', brightRed: '#df5067', white: '#d7dee9', brightWhite: '#ffffff',
    yellow: '#9a6700', brightYellow: '#b77900',
  },
  'tokyo-night': {
    background: '#1a1b26', foreground: '#c0caf5', cursor: '#7aa2f7',
    selectionBackground: '#33467c88', black: '#15161e', brightBlack: '#414868',
    blue: '#7aa2f7', brightBlue: '#8db0ff', cyan: '#7dcfff', brightCyan: '#a4daff',
    green: '#9ece6a', brightGreen: '#b9f27c', magenta: '#bb9af7', brightMagenta: '#c7a9ff',
    red: '#f7768e', brightRed: '#ff899d', white: '#a9b1d6', brightWhite: '#c0caf5',
    yellow: '#e0af68', brightYellow: '#faba4a',
  },
  'one-dark': {
    background: '#1e2127', foreground: '#abb2bf', cursor: '#528bff',
    selectionBackground: '#3e4451aa', black: '#1e2127', brightBlack: '#5c6370',
    blue: '#61afef', brightBlue: '#74bef9', cyan: '#56b6c2', brightCyan: '#6ecfd9',
    green: '#98c379', brightGreen: '#aed791', magenta: '#c678dd', brightMagenta: '#d48ee8',
    red: '#e06c75', brightRed: '#eb838b', white: '#abb2bf', brightWhite: '#e6ebf5',
    yellow: '#e5c07b', brightYellow: '#efd093',
  },
  'solarized-dark': {
    background: '#002b36', foreground: '#839496', cursor: '#93a1a1',
    selectionBackground: '#073642cc', black: '#073642', brightBlack: '#586e75',
    blue: '#268bd2', brightBlue: '#4aa3e3', cyan: '#2aa198', brightCyan: '#3ec2b7',
    green: '#859900', brightGreen: '#9fb600', magenta: '#d33682', brightMagenta: '#e65a9d',
    red: '#dc322f', brightRed: '#ec524f', white: '#eee8d5', brightWhite: '#fdf6e3',
    yellow: '#b58900', brightYellow: '#cfa10e',
  },
  dracula: {
    background: '#282a36', foreground: '#f8f8f2', cursor: '#bd93f9',
    selectionBackground: '#44475aaa', black: '#21222c', brightBlack: '#6272a4',
    blue: '#6272a4', brightBlue: '#8be9fd', cyan: '#8be9fd', brightCyan: '#a4ffff',
    green: '#50fa7b', brightGreen: '#69ff94', magenta: '#ff79c6', brightMagenta: '#ff92df',
    red: '#ff5555', brightRed: '#ff6e6e', white: '#f8f8f2', brightWhite: '#ffffff',
    yellow: '#f1fa8c', brightYellow: '#ffffa5',
  },
}

const cursorStyles = new Set<TerminalSettings['cursorStyle']>(['block', 'bar', 'underline'])
const themeNames = new Set<TerminalThemeName>(terminalThemeOptions.map((item) => item.id))

export function isValidHexColor(value: unknown): value is string {
  return typeof value === 'string' && /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.test(value.trim())
}

export function normalizeCustomTheme(value: unknown): CustomTerminalTheme | undefined {
  if (!value || typeof value !== 'object') return undefined
  const input = value as Partial<CustomTerminalTheme>
  const normalized: CustomTerminalTheme = {}
  if (isValidHexColor(input.background)) normalized.background = input.background.trim()
  if (isValidHexColor(input.foreground)) normalized.foreground = input.foreground.trim()
  if (isValidHexColor(input.cursor)) normalized.cursor = input.cursor.trim()
  if (isValidHexColor(input.selectionBackground)) normalized.selectionBackground = input.selectionBackground.trim()
  return Object.keys(normalized).length > 0 ? normalized : undefined
}

export function resolveTerminalTheme(settings: Pick<TerminalSettings, 'theme' | 'customTheme'>): ITheme {
  const base = terminalThemes[settings.theme] ?? terminalThemes.dark
  const custom = normalizeCustomTheme(settings.customTheme)
  if (!custom) return base
  return {
    ...base,
    ...(custom.background ? { background: custom.background } : {}),
    ...(custom.foreground ? { foreground: custom.foreground } : {}),
    ...(custom.cursor ? { cursor: custom.cursor } : {}),
    ...(custom.selectionBackground ? { selectionBackground: custom.selectionBackground } : {}),
  }
}

export function normalizeTerminalSettings(value: unknown): TerminalSettings {
  if (!value || typeof value !== 'object') {
    return { ...defaultTerminalSettings, shortcuts: { ...defaultShortcutBindings } }
  }
  const input = value as Partial<TerminalSettings>
  return {
    schemaVersion: 3,
    fontFamily: typeof input.fontFamily === 'string' && input.fontFamily.trim()
      ? input.fontFamily.trim()
      : defaultTerminalSettings.fontFamily,
    fontSize: clampNumber(input.fontSize, 10, 32, defaultTerminalSettings.fontSize),
    lineHeight: clampNumber(input.lineHeight, 1, 2, defaultTerminalSettings.lineHeight),
    theme: input.theme && themeNames.has(input.theme) ? input.theme : defaultTerminalSettings.theme,
    cursorStyle: input.cursorStyle && cursorStyles.has(input.cursorStyle)
      ? input.cursorStyle
      : defaultTerminalSettings.cursorStyle,
    cursorBlink: typeof input.cursorBlink === 'boolean' ? input.cursorBlink : defaultTerminalSettings.cursorBlink,
    scrollback: clampNumber(input.scrollback, 1_000, 100_000, defaultTerminalSettings.scrollback),
    copyOnSelect: typeof input.copyOnSelect === 'boolean' ? input.copyOnSelect : defaultTerminalSettings.copyOnSelect,
    rightClickAction: input.rightClickAction === 'paste' ? 'paste' : 'menu',
    middleClickPaste: typeof input.middleClickPaste === 'boolean' ? input.middleClickPaste : defaultTerminalSettings.middleClickPaste,
    customTheme: normalizeCustomTheme(input.customTheme),
    terminalPriorityShortcuts: typeof input.terminalPriorityShortcuts === 'boolean'
      ? input.terminalPriorityShortcuts
      : defaultTerminalSettings.terminalPriorityShortcuts,
    shortcuts: normalizeShortcutBindings(input.shortcuts),
    highlightRules: normalizeHighlightRules(input.highlightRules),
    bellNotificationEnabled: typeof input.bellNotificationEnabled === 'boolean'
      ? input.bellNotificationEnabled
      : defaultTerminalSettings.bellNotificationEnabled,
    longTaskNotificationEnabled: typeof input.longTaskNotificationEnabled === 'boolean'
      ? input.longTaskNotificationEnabled
      : defaultTerminalSettings.longTaskNotificationEnabled,
    longTaskThresholdSeconds: Math.round(clampNumber(input.longTaskThresholdSeconds, 3, 3600, defaultTerminalSettings.longTaskThresholdSeconds)),
    confirmCloseSession: typeof input.confirmCloseSession === 'boolean'
      ? input.confirmCloseSession
      : defaultTerminalSettings.confirmCloseSession,
    keepaliveEnabled: typeof input.keepaliveEnabled === 'boolean'
      ? input.keepaliveEnabled
      : defaultTerminalSettings.keepaliveEnabled,
    keepaliveSeconds: clampNumber(input.keepaliveSeconds, 5, 300, defaultTerminalSettings.keepaliveSeconds),
    autoReconnectEnabled: typeof input.autoReconnectEnabled === 'boolean'
      ? input.autoReconnectEnabled
      : defaultTerminalSettings.autoReconnectEnabled,
    autoReconnectMaxAttempts: clampNumber(input.autoReconnectMaxAttempts, 1, 10, defaultTerminalSettings.autoReconnectMaxAttempts),
    autoReconnectBaseDelaySeconds: clampNumber(input.autoReconnectBaseDelaySeconds, 1, 30, defaultTerminalSettings.autoReconnectBaseDelaySeconds),
    connectionTimeoutSeconds: clampNumber(input.connectionTimeoutSeconds, 5, 60, defaultTerminalSettings.connectionTimeoutSeconds),
    defaultDownloadDirectory: typeof input.defaultDownloadDirectory === 'string' ? input.defaultDownloadDirectory : '',
    transferMaxConcurrency: Math.round(clampNumber(input.transferMaxConcurrency, 1, 8, defaultTerminalSettings.transferMaxConcurrency)),
    transferBandwidthLimitKbps: Math.round(clampNumber(input.transferBandwidthLimitKbps, 0, 1_000_000, defaultTerminalSettings.transferBandwidthLimitKbps)),
    externalEditorCommand: normalizeEditorCommand(input.externalEditorCommand),
    language: input.language === 'en-US' ? 'en-US' : 'zh-CN',
    minimizeToTray: typeof input.minimizeToTray === 'boolean' ? input.minimizeToTray : defaultTerminalSettings.minimizeToTray,
    globalHotkeyEnabled: typeof input.globalHotkeyEnabled === 'boolean' ? input.globalHotkeyEnabled : defaultTerminalSettings.globalHotkeyEnabled,
    globalHotkey: normalizeGlobalHotkey(input.globalHotkey),
    quakeModeEnabled: typeof input.quakeModeEnabled === 'boolean' ? input.quakeModeEnabled : defaultTerminalSettings.quakeModeEnabled,
    checkUpdatesOnStartup: typeof input.checkUpdatesOnStartup === 'boolean'
      ? input.checkUpdatesOnStartup
      : defaultTerminalSettings.checkUpdatesOnStartup,
    lastUpdateCheckAt: normalizeOptionalText(input.lastUpdateCheckAt, 64),
    lastUpdateCheckResult: normalizeOptionalText(input.lastUpdateCheckResult, 160),
  }
}

function clampNumber(value: unknown, minimum: number, maximum: number, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value)
    ? Math.min(maximum, Math.max(minimum, value))
    : fallback
}

function normalizeOptionalText(value: unknown, maximumLength: number): string | undefined {
  if (typeof value !== 'string') return undefined
  const normalized = value.trim()
  return normalized && normalized.length <= maximumLength ? normalized : undefined
}

function normalizeEditorCommand(value: unknown): string {
  if (typeof value !== 'string') return ''
  const trimmed = value.trim()
  if (!trimmed || trimmed.length > 512 || /[\r\n\0]/.test(trimmed)) return ''
  return trimmed
}

function normalizeGlobalHotkey(value: unknown): string {
  const normalized = normalizeShortcut(value)
  if (!normalized || RESERVED_SHELL_SHORTCUTS.has(normalized)) {
    return defaultTerminalSettings.globalHotkey
  }
  return normalized
}
