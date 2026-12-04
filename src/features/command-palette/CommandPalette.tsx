import { useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from 'react'
import { ENVIRONMENT_TAG_META } from '../../domain/connection/types'
import { useI18n } from '../../lib/i18n'
import { Icon } from '../../components/Icon'
import { filterPaletteItems, PALETTE_KIND_LABEL, type PaletteItem } from './search'

interface CommandPaletteProps {
  open: boolean
  items: PaletteItem[]
  shortcutHint: string
  onClose: () => void
}

export function CommandPalette({ open, items, shortcutHint, onClose }: CommandPaletteProps) {
  const { locale, t } = useI18n()
  const [query, setQuery] = useState('')
  const [selectedIndex, setSelectedIndex] = useState(0)
  const inputRef = useRef<HTMLInputElement>(null)
  const previousFocusRef = useRef<HTMLElement | null>(null)

  const filtered = useMemo(() => filterPaletteItems(items, query), [items, query])

  useEffect(() => {
    if (open) {
      if (document.activeElement instanceof HTMLElement) {
        previousFocusRef.current = document.activeElement
      }
      setQuery('')
      setSelectedIndex(0)
      window.setTimeout(() => inputRef.current?.focus())
      return
    }
    const previous = previousFocusRef.current
    previousFocusRef.current = null
    if (previous?.isConnected) previous.focus()
  }, [open])

  useEffect(() => {
    setSelectedIndex(0)
  }, [query, filtered.length])

  if (!open) return null

  const execute = (item: PaletteItem | undefined) => {
    if (!item) return
    onClose()
    item.run()
  }

  const handleKeyDown = (event: ReactKeyboardEvent) => {
    if (event.key === 'Escape') {
      event.preventDefault()
      onClose()
      return
    }
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      setSelectedIndex((index) => (filtered.length ? (index + 1) % filtered.length : 0))
      return
    }
    if (event.key === 'ArrowUp') {
      event.preventDefault()
      setSelectedIndex((index) => (filtered.length ? (index - 1 + filtered.length) % filtered.length : 0))
      return
    }
    if (event.key === 'Enter') {
      event.preventDefault()
      execute(filtered[selectedIndex])
    }
  }

  return (
    <div
      className="command-palette-backdrop"
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose()
      }}
    >
      <section
        className="command-palette"
        role="dialog"
        aria-modal="true"
        aria-label={t('commandPaletteLabel')}
        onKeyDown={handleKeyDown}
      >
        <div className="command-palette-input">
          <Icon name="search" />
          <input
            ref={inputRef}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t('commandPalettePlaceholder')}
            aria-label={t('commandPaletteLabel')}
          />
          <kbd>{shortcutHint}</kbd>
        </div>
        <div className="command-palette-list" role="listbox" aria-label={t('commandPaletteLabel')}>
          {filtered.length === 0 ? (
            <div className="command-palette-empty">{t('commandPaletteEmpty')}</div>
          ) : (
            filtered.slice(0, 30).map((item, index) => {
              const env = item.environmentTag ? ENVIRONMENT_TAG_META[item.environmentTag] : undefined
              return (
                <button
                  key={item.id}
                  type="button"
                  role="option"
                  aria-selected={index === selectedIndex}
                  className={index === selectedIndex ? 'command-palette-item active' : 'command-palette-item'}
                  onMouseEnter={() => setSelectedIndex(index)}
                  onClick={() => execute(item)}
                >
                  <span className="command-palette-kind">{PALETTE_KIND_LABEL[item.kind][locale]}</span>
                  <span className="command-palette-main">
                    <strong>{item.title}</strong>
                    {item.subtitle && <small>{item.subtitle}</small>}
                  </span>
                  {env && (
                    <span className={`env-badge env-${item.environmentTag}`}>
                      <i aria-hidden="true" />
                      {env.shortLabel}
                    </span>
                  )}
                  {item.badge && <span className="command-palette-badge">{item.badge}</span>}
                  {item.shortcut && <kbd>{item.shortcut}</kbd>}
                </button>
              )
            })
          )}
        </div>
        <footer className="command-palette-footer">
          <span>{t('commandPaletteFooter')}</span>
          <span>{locale === 'en-US' ? `${filtered.length} available` : `${filtered.length} 项可用`}</span>
        </footer>
      </section>
    </div>
  )
}
