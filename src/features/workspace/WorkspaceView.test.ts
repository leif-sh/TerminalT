import { describe, expect, it } from 'vitest'
import { newlyAttachedSftpPanes } from './viewState'

describe('workspace SFTP visibility', () => {
  it('opens the explorer for new and replaced pane sessions only', () => {
    expect(newlyAttachedSftpPanes({}, { left: 'session-1' })).toEqual(['left'])
    expect(newlyAttachedSftpPanes({ left: 'session-1' }, { left: 'session-1' })).toEqual([])
    expect(newlyAttachedSftpPanes({ left: 'session-1' }, { left: 'session-2', right: 'session-3' })).toEqual(['left', 'right'])
  })
})
