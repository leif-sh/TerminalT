import { describe, expect, it } from 'vitest'
import { newlyAttachedSftpPanes, reconcileSyncBroadcast, reconcileZoomedPane } from './viewState'
import type { WorkspaceTab } from '../../domain/workspace/types'

describe('workspace SFTP visibility', () => {
  it('opens the explorer for new and replaced SSH pane sessions only, never localPty or serial', () => {
    const sessions = [
      { id: 'session-1', backend: 'ssh' as const },
      { id: 'session-2', backend: 'ssh' as const },
      { id: 'session-3', backend: 'localPty' as const },
      { id: 'session-4', backend: 'serial' as const },
    ]
    expect(newlyAttachedSftpPanes({}, { left: 'session-1', right: 'session-3', bottom: 'session-4' }, sessions)).toEqual(['left'])
    expect(newlyAttachedSftpPanes({ left: 'session-1' }, { left: 'session-1' }, sessions)).toEqual([])
    expect(newlyAttachedSftpPanes({ left: 'session-1' }, { left: 'session-2', right: 'session-3' }, sessions)).toEqual(['left'])
  })

  it('reconciles zoomed pane state when pane count drops to 1 or zoomed pane closes', () => {
    const splitTab: WorkspaceTab = {
      id: 't1',
      title: 'Split',
      activePaneId: 'p1',
      root: {
        type: 'split',
        id: 's1',
        direction: 'horizontal',
        ratio: 0.5,
        children: [{ type: 'leaf', id: 'p1' }, { type: 'leaf', id: 'p2' }],
      },
    }
    expect(reconcileZoomedPane({ t1: 'p1' }, splitTab)).toEqual({ t1: 'p1' })
    expect(reconcileZoomedPane({ t1: 'missing' }, splitTab)).toEqual({})
    const singleTab: WorkspaceTab = { id: 't1', title: 'Single', activePaneId: 'p1', root: { type: 'leaf', id: 'p1' } }
    expect(reconcileZoomedPane({ t1: 'p1' }, singleTab)).toEqual({})
  })
})

describe('workspace live sync broadcast invariants', () => {
  const tabA: WorkspaceTab = {
    id: 'tab-a',
    title: 'Cluster',
    activePaneId: 'p1',
    root: {
      type: 'split',
      id: 'split-1',
      direction: 'horizontal',
      ratio: 0.5,
      children: [
        { type: 'leaf', id: 'p1' },
        {
          type: 'split',
          id: 'split-2',
          direction: 'vertical',
          ratio: 0.5,
          children: [
            { type: 'leaf', id: 'p2' },
            { type: 'leaf', id: 'p3' },
          ],
        },
      ],
    },
  }

  it('auto-exits on tab switch and prunes disconnected panes below two', () => {
    const sessionsByPane = { p1: 's1', p2: 's2', p3: 's3' }
    const sessions = [
      { id: 's1', status: 'connected' as const },
      { id: 's2', status: 'connected' as const },
      { id: 's3', status: 'connected' as const },
    ]
    const active = { tabId: 'tab-a', paneIds: ['p1', 'p2', 'p3'], blurReminder: false }

    expect(reconcileSyncBroadcast(active, { ...tabA, id: 'tab-b' }, sessionsByPane, sessions)).toBeUndefined()

    const pruned = reconcileSyncBroadcast(
      active,
      tabA,
      sessionsByPane,
      [
        { id: 's1', status: 'connected' },
        { id: 's2', status: 'disconnected' },
        { id: 's3', status: 'connected' },
      ],
    )
    expect(pruned?.paneIds).toEqual(['p1', 'p3'])

    const collapsed = reconcileSyncBroadcast(
      pruned,
      tabA,
      sessionsByPane,
      [
        { id: 's1', status: 'connected' },
        { id: 's2', status: 'disconnected' },
        { id: 's3', status: 'disconnected' },
      ],
    )
    expect(collapsed).toBeUndefined()
  })
})
