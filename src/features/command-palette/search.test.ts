import { describe, expect, it } from 'vitest'
import { filterPaletteItems, scorePaletteItem } from './search'

describe('command palette search', () => {
  it('prioritizes exact and prefix title matches over subtitle and fuzzy matches', () => {
    const items = [
      { id: '1', title: '分屏终端', subtitle: 'prod-web-01', keywords: 'split' },
      { id: '2', title: 'prod-db-01', subtitle: '10.0.1.12', keywords: 'postgres' },
      { id: '3', title: 'prod', subtitle: 'production gateway', keywords: '' },
    ]
    const filtered = filterPaletteItems(items, 'prod')
    expect(filtered.map((item) => item.id)).toEqual(['3', '2', '1'])
  })

  it('supports fuzzy subsequence matching and rejects non-matching items', () => {
    expect(scorePaletteItem({ title: 'Production API', subtitle: '10.0.0.5' }, 'papi')).toBeGreaterThan(0)
    expect(scorePaletteItem({ title: 'Production API', subtitle: '10.0.0.5' }, 'zzz')).toBe(0)
  })
})
