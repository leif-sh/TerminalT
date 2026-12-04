import { useEffect } from 'react'
import type { ShortcutBindings } from '../../domain/terminal/shortcuts'
import { formatKeyboardEventToShortcut, matchesShortcut, RESERVED_SHELL_SHORTCUTS } from '../../domain/terminal/shortcuts'

interface WorkspaceShortcutOptions {
  enabled: boolean
  dialogOpen: boolean
  tabCount: number
  shortcuts: ShortcutBindings
  terminalPriorityShortcuts: boolean
  onOpenCommandPalette: () => void
  onCloseActivePane: () => void
  onCycleTab: () => void
  onActivateTabNumber: (index: number) => void
  onSplit: (direction: 'horizontal' | 'vertical') => void
  onMovePane: (offset: -1 | 1) => void
  onToggleSftp: () => void
  onToggleOperations: () => void
  onToggleZoomPane?: () => void
  onToggleFullscreen?: () => void
}

export function useWorkspaceShortcuts(options: WorkspaceShortcutOptions): void {
  useEffect(() => {
    const handleShortcut = (event: KeyboardEvent) => {
      if (options.dialogOpen || event.isComposing) return
      const target = event.target as HTMLElement | null
      const insideTerminal = Boolean(target?.closest('.xterm'))
      if (target?.matches('input, select, textarea') && !insideTerminal) return
      if (event.key === 'F11' && !event.ctrlKey && !event.altKey && !event.metaKey) {
        event.preventDefault()
        options.onToggleFullscreen?.()
        return
      }
      if (!event.ctrlKey && !event.altKey) return
      if (event.metaKey) return

      const formatted = formatKeyboardEventToShortcut(event)
      if (insideTerminal && options.terminalPriorityShortcuts && formatted) {
        if (RESERVED_SHELL_SHORTCUTS.has(formatted)) return
        if (
          !event.shiftKey
          && !event.altKey
          && !matchesShortcut(event, options.shortcuts.commandPalette)
          && !matchesShortcut(event, options.shortcuts.cycleTab)
        ) {
          return
        }
      }

      if (matchesShortcut(event, options.shortcuts.commandPalette)) {
        event.preventDefault()
        options.onOpenCommandPalette()
        return
      }
      if (!options.enabled) return

      if (matchesShortcut(event, options.shortcuts.closePane)) {
        event.preventDefault()
        options.onCloseActivePane()
        return
      }
      if (matchesShortcut(event, options.shortcuts.cycleTab) && options.tabCount > 1) {
        event.preventDefault()
        options.onCycleTab()
        return
      }
      if (matchesShortcut(event, options.shortcuts.splitHorizontal)) {
        event.preventDefault()
        options.onSplit('horizontal')
        return
      }
      if (matchesShortcut(event, options.shortcuts.splitVertical)) {
        event.preventDefault()
        options.onSplit('vertical')
        return
      }
      if (matchesShortcut(event, options.shortcuts.focusPrevPane)) {
        event.preventDefault()
        options.onMovePane(-1)
        return
      }
      if (matchesShortcut(event, options.shortcuts.focusNextPane)) {
        event.preventDefault()
        options.onMovePane(1)
        return
      }
      if (matchesShortcut(event, options.shortcuts.toggleSftp)) {
        event.preventDefault()
        options.onToggleSftp()
        return
      }
      if (matchesShortcut(event, options.shortcuts.toggleOperations)) {
        event.preventDefault()
        options.onToggleOperations()
        return
      }
      if (matchesShortcut(event, options.shortcuts.toggleZoomPane)) {
        event.preventDefault()
        options.onToggleZoomPane?.()
        return
      }
      if (matchesShortcut(event, options.shortcuts.toggleFullscreen)) {
        event.preventDefault()
        options.onToggleFullscreen?.()
        return
      }
      const tabNumber = Number(event.key)
      if (event.ctrlKey && !event.altKey && !event.shiftKey && tabNumber >= 1 && tabNumber <= 9) {
        event.preventDefault()
        options.onActivateTabNumber(tabNumber - 1)
      }
    }
    window.addEventListener('keydown', handleShortcut)
    return () => window.removeEventListener('keydown', handleShortcut)
  }, [options])
}
