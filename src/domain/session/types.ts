export type SessionBackendKind = 'ssh' | 'localPty' | 'serial'

export type SessionStatus =
  | 'connecting'
  | 'host-key-check'
  | 'authenticating'
  | 'connected'
  | 'disconnected'
  | 'failed'

export interface SessionState {
  id: string
  title: string
  status: SessionStatus
  startedAt: string
  backend?: SessionBackendKind
  lastError?: string
  disconnectReason?: string
  reconnectGeneration?: number
  reconnecting?: boolean
  autoReconnectAttempt?: number
  autoReconnectAt?: string
  autoReconnectCode?: string
}

export function isLocalSession(session?: Pick<SessionState, 'backend'>): boolean {
  return session?.backend === 'localPty'
}

export function isSerialSession(session?: Pick<SessionState, 'backend'>): boolean {
  return session?.backend === 'serial'
}

export interface SessionOutputPayload {
  sessionId: string
  data: number[]
}

export interface SessionStatusPayload {
  sessionId: string
  status: SessionStatus
  message?: string
  reasonCode?: string
  retryable?: boolean
  intentional?: boolean
}

export interface TerminalSize {
  columns: number
  rows: number
}
