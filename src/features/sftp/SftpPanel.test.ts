import { describe, expect, it } from 'vitest'
import type { RemoteDirectoryEntry, RemoteDirectoryListing } from '../../domain/sftp/types'
import {
  convertLineEnding,
  detectEditorLanguage,
  detectLineEnding,
  filterAndSortRemoteEntries,
  mergeDirectoryPage,
} from './viewState'

const first: RemoteDirectoryListing = {
  path: '/srv',
  entries: [{ name: 'a', path: '/srv/a', kind: 'file', size: 1, permissions: '-rw-r--r--' }],
  truncated: true,
  nextCursor: '1',
}

describe('SFTP tree pagination and productivity helpers', () => {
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

  it('filters and sorts directories first across name, size, and permissions', () => {
    const entries: RemoteDirectoryEntry[] = [
      { name: 'zebra.log', path: '/zebra.log', kind: 'file', size: 10, permissions: '-rw-r--r--', permissionMode: 0o644, modifiedAt: '2026-01-01T00:00:00Z' },
      { name: 'alpha.bin', path: '/alpha.bin', kind: 'file', size: 500, permissions: '-rwxr-xr-x', permissionMode: 0o755, modifiedAt: '2026-02-01T00:00:00Z' },
      { name: 'docs', path: '/docs', kind: 'directory', size: 0, permissions: 'drwxr-xr-x', permissionMode: 0o755, modifiedAt: '2026-01-15T00:00:00Z' },
    ]

    expect(filterAndSortRemoteEntries(entries, '', 'size', 'desc').map((e) => e.name)).toEqual([
      'docs',
      'alpha.bin',
      'zebra.log',
    ])
    expect(filterAndSortRemoteEntries(entries, 'al', 'name', 'asc').map((e) => e.name)).toEqual(['alpha.bin'])
    expect(filterAndSortRemoteEntries(entries, '', 'permissions', 'asc').map((e) => e.name)).toEqual([
      'docs',
      'zebra.log',
      'alpha.bin',
    ])
  })

  it('detects and converts line endings cleanly', () => {
    expect(detectLineEnding('a\nb\n')).toBe('lf')
    expect(detectLineEnding('a\r\nb\r\n')).toBe('crlf')
    expect(detectLineEnding('a\r\nb\n')).toBe('mixed')
    expect(convertLineEnding('a\r\nb\nc', 'crlf')).toBe('a\r\nb\r\nc')
    expect(convertLineEnding('a\r\nb\r\n', 'lf')).toBe('a\nb\n')
  })

  it('detects CodeMirror language from remote file paths', () => {
    expect(detectEditorLanguage('/etc/nginx/nginx.conf')).toBe('nginx')
    expect(detectEditorLanguage('/srv/app/Dockerfile.prod')).toBe('dockerfile')
    expect(detectEditorLanguage('/srv/app/Cargo.toml')).toBe('toml')
    expect(detectEditorLanguage('/srv/app/main.rs')).toBe('rust')
    expect(detectEditorLanguage('/srv/app/config.yaml')).toBe('yaml')
    expect(detectEditorLanguage('/srv/app/unknown.xyz')).toBe('plaintext')
  })
})
