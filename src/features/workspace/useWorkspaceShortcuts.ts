import { useEffect } from 'react'

interface WorkspaceShortcutOptions {
  enabled: boolean
  dialogOpen: boolean
  tabCount: number
  onCloseActivePane: () => void
  onCycleTab: () => void
  onActivateTabNumber: (index: number) => void
  onSplit: (direction: 'horizontal' | 'vertical') => void
  onMovePane: (offset: -1 | 1) => void
}

export const WORKSPACE_SHORTCUTS = [
  'Ctrl+W', 'Ctrl+Tab', 'Ctrl+1..9', 'Ctrl+Shift+E', 'Ctrl+Shift+D', 'Ctrl+Alt+Arrow',
] as const

export function useWorkspaceShortcuts(options: WorkspaceShortcutOptions): void {
  useEffect(() => {
    const handleShortcut = (event: KeyboardEvent) => {
      if (!options.enabled || options.dialogOpen || event.isComposing) return
      const target = event.target as HTMLElement | null
      if (target?.matches('input, select, textarea') && !target.closest('.xterm')) return
      if (!event.ctrlKey || event.metaKey) return
      const key = event.key.toLowerCase()
      if (!event.altKey && !event.shiftKey && key === 'w') {
        event.preventDefault(); options.onCloseActivePane(); return
      }
      if (!event.altKey && !event.shiftKey && event.key === 'Tab' && options.tabCount > 1) {
        event.preventDefault(); options.onCycleTab(); return
      }
      if (!event.altKey && event.shiftKey && (key === 'e' || key === 'd')) {
        event.preventDefault(); options.onSplit(key === 'e' ? 'horizontal' : 'vertical'); return
      }
      if (event.altKey && !event.shiftKey && event.key.startsWith('Arrow')) {
        event.preventDefault(); options.onMovePane(event.key === 'ArrowLeft' || event.key === 'ArrowUp' ? -1 : 1); return
      }
      const tabNumber = Number(event.key)
      if (!event.altKey && !event.shiftKey && tabNumber >= 1 && tabNumber <= 9) {
        event.preventDefault(); options.onActivateTabNumber(tabNumber - 1)
      }
    }
    window.addEventListener('keydown', handleShortcut)
    return () => window.removeEventListener('keydown', handleShortcut)
  }, [options])
}
