import { describe, expect, it } from 'vitest'
import {
  closePane, countPanes, createEmptyTab, emptyWorkspace, persistedWorkspace,
  resizeSplit, sanitizeWorkspace, splitPane,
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
})
