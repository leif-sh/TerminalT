import { describe, expect, it } from 'vitest'
import type { RemoteDirectoryListing } from '../../domain/sftp/types'
import { mergeDirectoryPage } from './viewState'

const first: RemoteDirectoryListing = {
  path: '/srv',
  entries: [{ name: 'a', path: '/srv/a', kind: 'file', size: 1, permissions: '-rw-r--r--' }],
  truncated: true,
  nextCursor: '1',
}

describe('SFTP tree pagination', () => {
  it('appends a matching page and replaces a different directory', () => {
    const second: RemoteDirectoryListing = {
      path: '/srv',
      entries: [{ name: 'b', path: '/srv/b', kind: 'file', size: 2, permissions: '-rw-r--r--' }],
      truncated: false,
    }
    expect(mergeDirectoryPage(first, second, '1').entries.map((entry) => entry.name)).toEqual(['a', 'b'])

    const other = { ...second, path: '/home' }
    expect(mergeDirectoryPage(first, other, '1')).toBe(other)
  })
})
