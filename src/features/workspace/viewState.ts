export function newlyAttachedSftpPanes(previous: Record<string, string>, next: Record<string, string>): string[] {
  return Object.entries(next)
    .filter(([paneId, sessionId]) => previous[paneId] !== sessionId)
    .map(([paneId]) => paneId)
}
