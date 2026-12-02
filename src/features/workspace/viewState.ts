import type { SessionState } from '../../domain/session/types'

export function newlyAttachedSftpPanes(
  previous: Record<string, string>,
  next: Record<string, string>,
  sessions: readonly Pick<SessionState, 'id' | 'backend'>[] = [],
): string[] {
  const localIds = new Set(sessions.filter((session) => session.backend === 'localPty').map((session) => session.id))
  return Object.entries(next)
    .filter(([paneId, sessionId]) => previous[paneId] !== sessionId && !localIds.has(sessionId))
    .map(([paneId]) => paneId)
}
