import { describe, expect, it } from 'vitest'
import {
  closePane, countPanes, createEmptyTab, emptyWorkspace, leafNodes, persistedWorkspace,
  resizeSplit, sanitizeWorkspace, splitPane, swapPanes,
} from './types'

describe('workspace layout tree', () => {
  it('splits, clamps ratios and closes an adjacent pane deterministically', () => {
    const tab = createEmptyTab()
    const secondId = 'pane-2'
    const split = splitPane(tab.root, tab.activePaneId, 'horizontal', secondId)
    expect(countPanes(split)).toBe(2)
    expect(resizeSplit(split, split.id, 0.01)).toMatchObject({ ratio: 0.2 })
    const closed = closePane(split, tab.activePaneId)
    expect(closed.root).toEqual({ type: 'leaf', id: secondId })
    expect(closed.nextActivePaneId).toBe(secondId)
  })

  it('supports the ten pane limit without mutating the prior tree', () => {
    let root = createEmptyTab().root
    let active = root.id
    for (let index = 1; index < 10; index += 1) {
      const next = `pane-${index}`
      root = splitPane(root, active, 'vertical', next)
      active = next
    }
    expect(countPanes(root)).toBe(10)
    expect(() => splitPane(root, active, 'vertical')).toThrow(/最多支持 10/)
    expect(countPanes(root)).toBe(10)
  })

  it('serializes only the declared restorable fields', () => {
    const tab = createEmptyTab('生产', {
      backendType: 'ssh',
      connectionId: 'saved-1', title: '生产',
      reconnect: { enabled: true, maxAttempts: 3, baseDelaySeconds: 2 },
    })
    const unsafe = {
      ...emptyWorkspace(), tabs: [tab], activeTabId: tab.id,
      password: 'secret', terminalBuffer: 'root shell', runtimeSessionId: 'runtime-1',
    }
    const serialized = JSON.stringify(persistedWorkspace(unsafe))
    expect(serialized).toContain('saved-1')
    expect(serialized).not.toMatch(/secret|root shell|runtime-1|password|terminalBuffer/)
  })

  it('upgrades v1 workspace and preserves mixed localPty and ssh panes without leaking env', () => {
    const v1 = {
      schemaVersion: 1,
      activeTabId: 't1',
      tabs: [{
        id: 't1',
        title: 'Mixed',
        activePaneId: 'p1',
        root: {
          type: 'split',
          id: 's1',
          direction: 'horizontal',
          ratio: 0.5,
          children: [
            { type: 'leaf', id: 'p1', sessionRef: { connectionId: 'ssh-1', title: 'SSH', reconnect: { enabled: true, maxAttempts: 3, baseDelaySeconds: 2 } } },
            { type: 'leaf', id: 'p2', sessionRef: { backendType: 'localPty', localProfileId: 'detected-pwsh', title: 'PWSH', env: [{ key: 'TOKEN', value: 'bad' }], reconnect: { enabled: false, maxAttempts: 3, baseDelaySeconds: 2 } } },
          ],
        },
      }],
      recentlyClosed: [],
    }
    const sanitized = sanitizeWorkspace(v1)
    expect(sanitized.schemaVersion).toBe(2)
    const serialized = JSON.stringify(sanitized)
    expect(serialized).toContain('"backendType":"ssh"')
    expect(serialized).toContain('"backendType":"localPty"')
    expect(serialized).toContain('detected-pwsh')
    expect(serialized).not.toContain('TOKEN')
  })

  it('falls back to an empty workspace for an unsupported schema', () => {
    expect(sanitizeWorkspace({ schemaVersion: 99, tabs: [{ password: 'secret' }] })).toEqual(emptyWorkspace())
  })

  it('swaps panes in 2-pane and 4-pane trees and preserves serial refs', () => {
    const tab = createEmptyTab('Swap')
    const p1 = tab.activePaneId
    let root = splitPane(tab.root, p1, 'horizontal', 'p2')
    expect(leafNodes(root).map((l) => l.id)).toEqual([p1, 'p2'])
    root = swapPanes(root, p1, 'p2')
    expect(leafNodes(root).map((l) => l.id)).toEqual(['p2', p1])

    root = splitPane(root, 'p2', 'vertical', 'p3')
    root = splitPane(root, p1, 'vertical', 'p4')
    const swapped4 = swapPanes(root, 'p3', 'p4')
    expect(leafNodes(swapped4).map((l) => l.id)).toEqual(['p2', 'p4', p1, 'p3'])
    expect(swapPanes(swapped4, 'p3', 'missing')).toEqual(swapped4)

    const serialSnap = sanitizeWorkspace({
      schemaVersion: 2,
      activeTabId: 't-serial',
      tabs: [{
        id: 't-serial',
        title: 'COM3',
        activePaneId: 'p-serial',
        root: {
          type: 'leaf',
          id: 'p-serial',
          sessionRef: {
            backendType: 'serial',
            serialProfileId: 'sp-1',
            title: 'COM3',
            reconnect: { enabled: false, maxAttempts: 3, baseDelaySeconds: 2 },
          },
        },
      }],
      recentlyClosed: [],
    })
    expect(serialSnap.tabs).toHaveLength(1)
    expect(leafNodes(serialSnap.tabs[0].root)[0].sessionRef?.backendType).toBe('serial')
  })
})
