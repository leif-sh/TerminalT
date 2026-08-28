import type { RemoteDirectoryListing } from '../../domain/sftp/types'

export function mergeDirectoryPage(current: RemoteDirectoryListing | undefined, next: RemoteDirectoryListing, cursor?: string): RemoteDirectoryListing {
  return cursor && current?.path === next.path
    ? { ...next, entries: [...current.entries, ...next.entries] }
    : next
}
