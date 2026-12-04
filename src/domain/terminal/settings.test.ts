import { describe, expect, it } from 'vitest'
import { defaultTerminalSettings, normalizeTerminalSettings, resolveTerminalTheme } from './settings'

describe('terminal settings', () => {
  it('uses safe defaults for invalid persisted data', () => {
    expect(normalizeTerminalSettings(null)).toEqual(defaultTerminalSettings)
    expect(normalizeTerminalSettings({ fontSize: 'large', cursorStyle: 'beam' })).toMatchObject({
      fontSize: 14,
      cursorStyle: 'bar',
      confirmCloseSession: true,
      keepaliveEnabled: true,
      keepaliveSeconds: 30,
      connectionTimeoutSeconds: 15,
    })
  })

  it('clamps numeric settings to supported ranges', () => {
    expect(normalizeTerminalSettings({ fontSize: 99, lineHeight: 0.5, scrollback: 300 })).toMatchObject({
      fontSize: 32,
      lineHeight: 1,
      scrollback: 1_000,
    })
  })

  it('normalizes keepalive preferences', () => {
    expect(normalizeTerminalSettings({ keepaliveEnabled: false, keepaliveSeconds: 999 })).toMatchObject({
      keepaliveEnabled: false,
      keepaliveSeconds: 300,
    })
  })

  it('keeps auto reconnect opt-in and clamps its retry policy', () => {
    expect(normalizeTerminalSettings({ autoReconnectEnabled: true, autoReconnectMaxAttempts: 99, autoReconnectBaseDelaySeconds: 0 })).toMatchObject({
      autoReconnectEnabled: true,
      autoReconnectMaxAttempts: 10,
      autoReconnectBaseDelaySeconds: 1,
    })
  })

  it('normalizes connection timeout and download directory', () => {
    expect(normalizeTerminalSettings({ connectionTimeoutSeconds: 90, defaultDownloadDirectory: 'D:\\Downloads' })).toMatchObject({
      connectionTimeoutSeconds: 60,
      defaultDownloadDirectory: 'D:\\Downloads',
    })
  })

  it('upgrades v2 settings and resolves custom theme overrides', () => {
    const normalized = normalizeTerminalSettings({
      schemaVersion: 2,
      theme: 'dracula',
      copyOnSelect: true,
      rightClickAction: 'paste',
      customTheme: { background: '#112233', foreground: 'invalid' },
    })
    expect(normalized).toMatchObject({
      schemaVersion: 3,
      theme: 'dracula',
      copyOnSelect: true,
      rightClickAction: 'paste',
      middleClickPaste: true,
      terminalPriorityShortcuts: true,
      customTheme: { background: '#112233' },
    })
    expect(resolveTerminalTheme(normalized).background).toBe('#112233')
    expect(resolveTerminalTheme(normalized).foreground).toBe('#f8f8f2')
  })

  it('normalizes and clamps transfer and external editor settings', () => {
    expect(normalizeTerminalSettings({
      transferMaxConcurrency: 99,
      transferBandwidthLimitKbps: -10,
      externalEditorCommand: '  code  ',
    })).toMatchObject({
      transferMaxConcurrency: 8,
      transferBandwidthLimitKbps: 0,
      externalEditorCommand: 'code',
    })

    expect(normalizeTerminalSettings({
      transferMaxConcurrency: 0,
      transferBandwidthLimitKbps: 2_000_000,
      externalEditorCommand: 'code\n--wait',
    })).toMatchObject({
      transferMaxConcurrency: 1,
      transferBandwidthLimitKbps: 1_000_000,
      externalEditorCommand: '',
    })
  })

  it('normalizes highlight rules and notification threshold bounds', () => {
    const normalized = normalizeTerminalSettings({
      bellNotificationEnabled: false,
      longTaskNotificationEnabled: true,
      longTaskThresholdSeconds: 1,
      highlightRules: [
        {
          id: 'r1',
          name: 'Error',
          pattern: 'ERROR',
          isRegex: false,
          caseSensitive: false,
          foreground: '#FB7185',
          enabled: true,
        },
        {
          id: 'r-invalid-color',
          name: 'Bad',
          pattern: 'WARN',
          isRegex: false,
          caseSensitive: false,
          foreground: '#f00',
          enabled: true,
        },
      ],
    })
    expect(normalized.bellNotificationEnabled).toBe(false)
    expect(normalized.longTaskThresholdSeconds).toBe(3)
    expect(normalized.highlightRules).toHaveLength(1)
    expect(normalized.highlightRules[0].foreground).toBe('#fb7185')
  })

  it('normalizes language and desktop integration settings', () => {
    expect(normalizeTerminalSettings({
      language: 'en-US',
      minimizeToTray: true,
      globalHotkeyEnabled: true,
      globalHotkey: 'alt+ctrl+space',
      quakeModeEnabled: true,
    })).toMatchObject({
      language: 'en-US',
      minimizeToTray: true,
      globalHotkeyEnabled: true,
      globalHotkey: 'Ctrl+Alt+Space',
      quakeModeEnabled: true,
    })

    expect(normalizeTerminalSettings({
      language: 'invalid',
      globalHotkey: 'Ctrl+W',
    })).toMatchObject({
      language: 'zh-CN',
      globalHotkey: 'Ctrl+Alt+T',
    })
  })
})
