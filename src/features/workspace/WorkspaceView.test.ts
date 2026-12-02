import { describe, expect, it } from 'vitest'
import { newlyAttachedSftpPanes } from './viewState'

describe('workspace SFTP visibility', () => {
  it('opens the explorer for new and replaced SSH pane sessions only, never localPty', () => {
    const sessions = [
      { id: 'session-1', backend: 'ssh' as const },
      { id: 'session-2', backend: 'ssh' as const },
      { id: 'session-3', backend: 'localPty' as const },
    ]
    expect(newlyAttachedSftpPanes({}, { left: 'session-1', right: 'session-3' }, sessions)).toEqual(['left'])
    expect(newlyAttachedSftpPanes({ left: 'session-1' }, { left: 'session-1' }, sessions)).toEqual([])
    expect(newlyAttachedSftpPanes({ left: 'session-1' }, { left: 'session-2', right: 'session-3' }, sessions)).toEqual(['left'])
  })
})
