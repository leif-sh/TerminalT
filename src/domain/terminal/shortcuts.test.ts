import { describe, expect, it } from 'vitest'
import {
  defaultShortcutBindings,
  formatKeyboardEventToShortcut,
  matchesShortcut,
  normalizeShortcut,
  normalizeShortcutBindings,
  validateShortcutBindings,
} from './shortcuts'

describe('terminal shortcuts', () => {
  it('normalizes modifiers and key names deterministically', () => {
    expect(normalizeShortcut('shift+ctrl+w')).toBe('Ctrl+Shift+W')
    expect(normalizeShortcut('alt + ctrl + left')).toBe('Ctrl+Alt+ArrowLeft')
    expect(normalizeShortcut('ctrl+tab')).toBe('Ctrl+Tab')
    expect(normalizeShortcut('W')).toBeUndefined()
    expect(normalizeShortcut('Ctrl+')).toBeUndefined()
  })

  it('formats and matches keyboard events', () => {
    const event = { key: 'k', ctrlKey: true, altKey: false, shiftKey: false, metaKey: false }
    expect(formatKeyboardEventToShortcut(event)).toBe('Ctrl+K')
    expect(matchesShortcut(event, 'ctrl+k')).toBe(true)
    expect(matchesShortcut({ ...event, shiftKey: true }, 'Ctrl+K')).toBe(false)
    expect(matchesShortcut({ ...event, metaKey: true }, 'Ctrl+K')).toBe(false)
  })

  it('rejects invalid, reserved shell, and conflicting shortcuts', () => {
    expect(validateShortcutBindings(defaultShortcutBindings)).toBeUndefined()
    expect(validateShortcutBindings({ ...defaultShortcutBindings, closePane: 'W' })?.code).toBe('SHORTCUT-INVALID')
    expect(validateShortcutBindings({ ...defaultShortcutBindings, closePane: 'Ctrl+W' })?.code).toBe('SHORTCUT-RESERVED-KEY')
    expect(validateShortcutBindings({ ...defaultShortcutBindings, closePane: 'Ctrl+K' })?.code).toBe('SHORTCUT-CONFLICT')
  })

  it('falls back safely when persisted shortcuts conflict', () => {
    expect(normalizeShortcutBindings({ closePane: 'Ctrl+K', commandPalette: 'Ctrl+K' })).toEqual(defaultShortcutBindings)
  })

  it('includes stage 18 zoom and fullscreen shortcuts with safe defaults', () => {
    expect(defaultShortcutBindings.toggleZoomPane).toBe('Ctrl+Shift+Z')
    expect(defaultShortcutBindings.toggleFullscreen).toBe('Ctrl+Alt+F')
    const upgraded = normalizeShortcutBindings({ closePane: 'Ctrl+Shift+W' })
    expect(upgraded.toggleZoomPane).toBe('Ctrl+Shift+Z')
    expect(upgraded.toggleFullscreen).toBe('Ctrl+Alt+F')
  })
})
