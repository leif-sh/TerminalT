import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from 'react'
import { Icon, type IconName } from './Icon'

export function nextMenuIndex(
  current: number,
  count: number,
  direction: 'next' | 'prev' | 'first' | 'last',
): number {
  if (count <= 0) return -1
  if (direction === 'first') return 0
  if (direction === 'last') return count - 1
  if (current < 0 || current >= count) {
    return direction === 'next' ? 0 : count - 1
  }
  return direction === 'next'
    ? (current + 1) % count
    : (current - 1 + count) % count
}

interface DropdownMenuContextValue {
  close: (restoreFocus?: boolean) => void
}

const DropdownMenuContext = createContext<DropdownMenuContextValue | null>(null)

export interface DropdownMenuProps {
  triggerIcon?: IconName
  triggerLabel?: string
  showCaret?: boolean
  triggerClassName?: string
  ariaLabel: string
  title?: string
  active?: boolean
  indicatorDot?: boolean
  align?: 'left' | 'right'
  disabled?: boolean
  children: ReactNode
}

export function DropdownMenu({
  triggerIcon,
  triggerLabel,
  showCaret = false,
  triggerClassName = 'toolbar-button',
  ariaLabel,
  title,
  active = false,
  indicatorDot = false,
  align = 'right',
  disabled = false,
  children,
}: DropdownMenuProps) {
  const [open, setOpen] = useState(false)
  const rootRef = useRef<HTMLDivElement>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const panelRef = useRef<HTMLDivElement>(null)
  const menuId = useId()

  const close = useCallback((restoreFocus = false) => {
    setOpen(false)
    if (restoreFocus) {
      triggerRef.current?.focus()
    }
  }, [])

  useEffect(() => {
    if (disabled && open) setOpen(false)
  }, [disabled, open])

  useEffect(() => {
    if (!open) return
    const handlePointerDown = (event: PointerEvent) => {
      if (rootRef.current && !rootRef.current.contains(event.target as Node)) {
        setOpen(false)
      }
    }
    const handleWindowKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        event.stopPropagation()
        close(true)
      }
    }
    document.addEventListener('pointerdown', handlePointerDown, true)
    window.addEventListener('keydown', handleWindowKeyDown, true)
    return () => {
      document.removeEventListener('pointerdown', handlePointerDown, true)
      window.removeEventListener('keydown', handleWindowKeyDown, true)
    }
  }, [close, open])

  const getEnabledItems = () => {
    if (!panelRef.current) return []
    return Array.from(
      panelRef.current.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)'),
    )
  }

  const moveFocus = (direction: 'next' | 'prev' | 'first' | 'last') => {
    const items = getEnabledItems()
    if (items.length === 0) return
    const activeIndex = items.indexOf(document.activeElement as HTMLButtonElement)
    const nextIdx = nextMenuIndex(activeIndex, items.length, direction)
    if (nextIdx >= 0) items[nextIdx]?.focus()
  }

  const handlePanelKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      event.stopPropagation()
      moveFocus('next')
    } else if (event.key === 'ArrowUp') {
      event.preventDefault()
      event.stopPropagation()
      moveFocus('prev')
    } else if (event.key === 'Home') {
      event.preventDefault()
      event.stopPropagation()
      moveFocus('first')
    } else if (event.key === 'End') {
      event.preventDefault()
      event.stopPropagation()
      moveFocus('last')
    }
  }

  const handleTriggerKeyDown = (event: ReactKeyboardEvent<HTMLButtonElement>) => {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      event.stopPropagation()
      if (!open) {
        setOpen(true)
        const dir = event.key === 'ArrowDown' ? 'first' : 'last'
        window.requestAnimationFrame(() => moveFocus(dir))
      } else {
        moveFocus(event.key === 'ArrowDown' ? 'next' : 'prev')
      }
    }
  }

  const classes = [triggerClassName, active || open ? 'active' : ''].filter(Boolean).join(' ')

  return (
    <div className="dropdown-menu-root" ref={rootRef}>
      <button
        ref={triggerRef}
        type="button"
        className={classes}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        aria-label={ariaLabel}
        title={title ?? ariaLabel}
        disabled={disabled}
        onClick={() => setOpen((current) => !current)}
        onKeyDown={handleTriggerKeyDown}
      >
        {triggerIcon && <Icon name={triggerIcon} />}
        {triggerLabel && <span className="dropdown-trigger-label">{triggerLabel}</span>}
        {indicatorDot && <span className="menu-indicator-dot" aria-hidden="true" />}
        {showCaret && <Icon name="chevronDown" className="dropdown-caret" />}
      </button>
      {open && (
        <DropdownMenuContext.Provider value={{ close }}>
          <div
            ref={panelRef}
            id={menuId}
            role="menu"
            aria-label={ariaLabel}
            className={`dropdown-panel align-${align}`}
            onKeyDown={handlePanelKeyDown}
          >
            {children}
          </div>
        </DropdownMenuContext.Provider>
      )}
    </div>
  )
}

export function MenuSection({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div role="group" aria-label={label} className="dropdown-section">
      <div className="dropdown-section-label">{label}</div>
      {children}
    </div>
  )
}

export function MenuDivider() {
  return <div role="separator" className="dropdown-divider" />
}

export interface MenuItemProps {
  icon?: IconName
  label: string
  hint?: string
  shortcut?: string
  active?: boolean
  danger?: boolean
  disabled?: boolean
  onClick: () => void
}

export function MenuItem({
  icon,
  label,
  hint,
  shortcut,
  active = false,
  danger = false,
  disabled = false,
  onClick,
}: MenuItemProps) {
  const ctx = useContext(DropdownMenuContext)
  const className = [
    'dropdown-item',
    active ? 'active' : '',
    danger ? 'danger' : '',
  ].filter(Boolean).join(' ')

  return (
    <button
      type="button"
      role="menuitem"
      className={className}
      disabled={disabled}
      onClick={() => {
        ctx?.close(false)
        onClick()
      }}
    >
      {icon && <Icon name={icon} className="dropdown-item-icon" />}
      <span className="dropdown-item-body">
        <span className="dropdown-item-label">{label}</span>
        {hint && <span className="dropdown-item-hint">{hint}</span>}
      </span>
      {shortcut && <kbd className="dropdown-item-shortcut">{shortcut}</kbd>}
    </button>
  )
}
