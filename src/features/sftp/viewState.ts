import type {
  LocalDirectoryEntry,
  RemoteDirectoryEntry,
  RemoteDirectoryListing,
  SftpSortDirection,
  SftpSortKey,
} from '../../domain/sftp/types'

export function mergeDirectoryPage(
  current: RemoteDirectoryListing | undefined,
  next: RemoteDirectoryListing,
  cursor?: string,
): RemoteDirectoryListing {
  return cursor && current?.path === next.path
    ? { ...next, entries: [...current.entries, ...next.entries] }
    : next
}

export function filterAndSortRemoteEntries(
  entries: RemoteDirectoryEntry[],
  query: string,
  sortKey: SftpSortKey,
  sortDirection: SftpSortDirection,
): RemoteDirectoryEntry[] {
  const normalizedQuery = query.trim().toLowerCase()
  const filtered = normalizedQuery
    ? entries.filter((entry) => entry.name.toLowerCase().includes(normalizedQuery))
    : [...entries]
  const factor = sortDirection === 'asc' ? 1 : -1

  return filtered.sort((left, right) => {
    const leftDir = left.kind === 'directory'
    const rightDir = right.kind === 'directory'
    if (leftDir !== rightDir) return leftDir ? -1 : 1

    let cmp = 0
    if (sortKey === 'size') {
      cmp = left.size - right.size
    } else if (sortKey === 'modifiedAt') {
      cmp = (left.modifiedAt ?? '').localeCompare(right.modifiedAt ?? '')
    } else if (sortKey === 'permissions') {
      cmp = (left.permissionMode ?? 0) - (right.permissionMode ?? 0)
    } else {
      cmp = left.name.toLowerCase().localeCompare(right.name.toLowerCase())
    }
    if (cmp !== 0) return cmp * factor
    return left.name.toLowerCase().localeCompare(right.name.toLowerCase())
  })
}

export function filterAndSortLocalEntries(
  entries: LocalDirectoryEntry[],
  query: string,
  sortKey: SftpSortKey,
  sortDirection: SftpSortDirection,
): LocalDirectoryEntry[] {
  const normalizedQuery = query.trim().toLowerCase()
  const filtered = normalizedQuery
    ? entries.filter((entry) => entry.name.toLowerCase().includes(normalizedQuery))
    : [...entries]
  const factor = sortDirection === 'asc' ? 1 : -1

  return filtered.sort((left, right) => {
    const leftDir = left.kind === 'directory'
    const rightDir = right.kind === 'directory'
    if (leftDir !== rightDir) return leftDir ? -1 : 1

    let cmp = 0
    if (sortKey === 'size') {
      cmp = left.size - right.size
    } else if (sortKey === 'modifiedAt') {
      cmp = (left.modifiedAt ?? '').localeCompare(right.modifiedAt ?? '')
    } else {
      cmp = left.name.toLowerCase().localeCompare(right.name.toLowerCase())
    }
    if (cmp !== 0) return cmp * factor
    return left.name.toLowerCase().localeCompare(right.name.toLowerCase())
  })
}

export function detectLineEnding(content: string): 'lf' | 'crlf' | 'mixed' {
  let hasCrlf = false
  let hasLf = false
  for (let index = 0; index < content.length; index += 1) {
    if (content[index] === '\n') {
      if (index > 0 && content[index - 1] === '\r') {
        hasCrlf = true
      } else {
        hasLf = true
      }
      if (hasCrlf && hasLf) return 'mixed'
    }
  }
  return hasCrlf ? 'crlf' : 'lf'
}

export function convertLineEnding(content: string, target: 'lf' | 'crlf'): string {
  const normalizedLf = content.replace(/\r\n/g, '\n')
  return target === 'crlf' ? normalizedLf.replace(/\n/g, '\r\n') : normalizedLf
}

export type EditorLanguageId =
  | 'javascript'
  | 'typescript'
  | 'json'
  | 'python'
  | 'yaml'
  | 'xml'
  | 'html'
  | 'css'
  | 'markdown'
  | 'sql'
  | 'rust'
  | 'shell'
  | 'nginx'
  | 'toml'
  | 'ini'
  | 'dockerfile'
  | 'plaintext'

export function detectEditorLanguage(path: string): EditorLanguageId {
  const fileName = path.split('/').pop()?.toLowerCase() ?? ''
  if (fileName === 'dockerfile' || fileName.startsWith('dockerfile.')) return 'dockerfile'
  if (fileName.endsWith('.ts') || fileName.endsWith('.tsx')) return 'typescript'
  if (fileName.endsWith('.js') || fileName.endsWith('.jsx') || fileName.endsWith('.mjs') || fileName.endsWith('.cjs')) return 'javascript'
  if (fileName.endsWith('.json') || fileName.endsWith('.jsonc')) return 'json'
  if (fileName.endsWith('.py')) return 'python'
  if (fileName.endsWith('.yml') || fileName.endsWith('.yaml')) return 'yaml'
  if (fileName.endsWith('.xml') || fileName.endsWith('.svg')) return 'xml'
  if (fileName.endsWith('.html') || fileName.endsWith('.htm')) return 'html'
  if (fileName.endsWith('.css') || fileName.endsWith('.scss')) return 'css'
  if (fileName.endsWith('.md') || fileName.endsWith('.markdown')) return 'markdown'
  if (fileName.endsWith('.sql')) return 'sql'
  if (fileName.endsWith('.rs')) return 'rust'
  if (fileName.endsWith('.sh') || fileName.endsWith('.bash') || fileName.endsWith('.zsh') || fileName === '.bashrc' || fileName === '.zshrc') return 'shell'
  if (fileName.endsWith('.conf') && path.includes('nginx')) return 'nginx'
  if (fileName.endsWith('.toml')) return 'toml'
  if (fileName.endsWith('.ini') || fileName.endsWith('.env') || fileName.endsWith('.cnf')) return 'ini'
  return 'plaintext'
}
