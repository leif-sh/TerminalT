import { describe, expect, it } from 'vitest'
import { DropdownMenu, MenuDivider, MenuItem, MenuSection, nextMenuIndex } from './DropdownMenu'

describe('DropdownMenu helpers', () => {
  it('returns -1 when menu has no enabled items', () => {
    expect(nextMenuIndex(0, 0, 'next')).toBe(-1)
    expect(nextMenuIndex(0, -2, 'prev')).toBe(-1)
    expect(nextMenuIndex(-1, 0, 'first')).toBe(-1)
    expect(nextMenuIndex(-1, 0, 'last')).toBe(-1)
  })

  it('jumps to first and last items explicitly', () => {
    expect(nextMenuIndex(2, 5, 'first')).toBe(0)
    expect(nextMenuIndex(0, 5, 'last')).toBe(4)
  })

  it('handles unset or out-of-range current index', () => {
    expect(nextMenuIndex(-1, 4, 'next')).toBe(0)
    expect(nextMenuIndex(-1, 4, 'prev')).toBe(3)
    expect(nextMenuIndex(9, 4, 'next')).toBe(0)
    expect(nextMenuIndex(9, 4, 'prev')).toBe(3)
  })

  it('wraps around forward and backward', () => {
    expect(nextMenuIndex(0, 3, 'next')).toBe(1)
    expect(nextMenuIndex(2, 3, 'next')).toBe(0)
    expect(nextMenuIndex(0, 3, 'prev')).toBe(2)
    expect(nextMenuIndex(2, 3, 'prev')).toBe(1)
  })

  it('exports menu components cleanly', () => {
    expect(typeof DropdownMenu).toBe('function')
    expect(typeof MenuSection).toBe('function')
    expect(typeof MenuDivider).toBe('function')
    expect(typeof MenuItem).toBe('function')
  })
})
