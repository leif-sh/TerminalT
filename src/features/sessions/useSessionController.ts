import { useCallback, useEffect, useReducer, useRef } from 'react'
import type { SessionState, SessionStatusPayload } from '../../domain/session/types'
import type { StartLocalSessionRequest } from '../../domain/local/types'
import type { StartSerialSessionRequest } from '../../domain/serial/types'
import type { StartContainerSessionRequest } from '../../domain/containers/types'
import {
  closeSession as closeRuntimeSession,
  autoReconnectSavedConnection,
  connectSavedConnection,
  connectSsh,
  listenToSessionStatus,
  normalizeCommandError,
  reconnectSavedConnection,
  reconnectSsh,
  restartLocalSession as restartRuntimeLocalSession,
  startContainerSession as startRuntimeContainerSession,
  startLocalSession as startRuntimeLocalSession,
  startSerialSession as startRuntimeSerialSession,
  type DetachedSessionTransfer,
  type KeepaliveOptions,
} from '../../lib/ipc'
import type { ConnectionDraft, ConnectionRequest, HostKeyApproval } from '../../domain/connection/types'
import type { TerminalSettings } from '../../domain/terminal/settings'

export type SessionReconnectSource =
  | { kind: 'saved'; connectionId: string; draft: ConnectionDraft }
  | { kind: 'request'; draft: ConnectionDraft }
  | { kind: 'local'; profileId?: string; request: StartLocalSessionRequest }
  | { kind: 'serial'; profileId?: string; request: StartSerialSessionRequest }

export interface ManagedSession extends SessionState {
  reconnectSource: SessionReconnectSource
  reconnectGeneration: number
  reconnecting: boolean
  autoReconnectAttempt?: number
  autoReconnectAt?: string
  autoReconnectCode?: string
}

interface SessionControllerState {
  sessions: ManagedSession[]
  activeSessionId?: string
  pending: boolean
  error?: string
}

type SessionAction =
  | { type: 'create-started' }
  | { type: 'created'; session: ManagedSession }
  | { type: 'create-failed'; message: string }
  | { type: 'status-changed'; payload: SessionStatusPayload }
  | { type: 'activated'; sessionId: string }
  | { type: 'closed'; sessionId: string }
  | { type: 'reconnect-started'; sessionId: string }
  | { type: 'reconnected'; sessionId: string; session: SessionState }
  | { type: 'reconnect-failed'; sessionId: string; message: string }
  | { type: 'reconnect-scheduled'; sessionId: string; attempt: number; reconnectAt: string; code?: string }
  | { type: 'reconnect-cancelled'; sessionId: string }
  | { type: 'adopted'; sessions: ManagedSession[] }
  | { type: 'released'; sessionId: string }

export const initialSessionControllerState: SessionControllerState = {
  sessions: [],
  pending: false,
}

export function sessionReducer(
  state: SessionControllerState,
  action: SessionAction,
): SessionControllerState {
  switch (action.type) {
    case 'create-started':
      return { ...state, pending: true, error: undefined }
    case 'created':
      return {
        ...state,
        pending: false,
        sessions: [...state.sessions, action.session],
        activeSessionId: action.session.id,
      }
    case 'create-failed':
      return { ...state, pending: false, error: action.message }
    case 'status-changed':
      return {
        ...state,
        sessions: state.sessions.map((session) =>
          session.id === action.payload.sessionId
            ? {
                ...session,
                status: action.payload.status,
                lastError: action.payload.status === 'failed' ? action.payload.message : undefined,
                disconnectReason: action.payload.status === 'disconnected'
                  ? action.payload.message
                  : undefined,
              }
            : session,
        ),
      }
    case 'activated':
      return { ...state, activeSessionId: action.sessionId }
    case 'closed': {
      const closedIndex = state.sessions.findIndex((session) => session.id === action.sessionId)
      const remaining = state.sessions.filter((session) => session.id !== action.sessionId)
      return {
        ...state,
        sessions: remaining,
        activeSessionId:
          state.activeSessionId === action.sessionId
            ? remaining[Math.min(closedIndex, remaining.length - 1)]?.id
            : state.activeSessionId,
      }
    }
    case 'reconnect-started':
      return {
        ...state,
        error: undefined,
        sessions: state.sessions.map((session) => session.id === action.sessionId
          ? {
              ...session,
              status: 'connecting',
              lastError: undefined,
              reconnecting: true,
              reconnectGeneration: session.reconnectGeneration + 1,
              autoReconnectAt: undefined,
            }
          : session),
      }
    case 'reconnected':
      return {
        ...state,
        sessions: state.sessions.map((session) => session.id === action.sessionId
          ? {
              ...session,
              ...action.session,
              id: action.sessionId,
              reconnectSource: session.reconnectSource,
              reconnectGeneration: session.reconnectGeneration,
              reconnecting: false,
              lastError: undefined,
              disconnectReason: undefined,
              autoReconnectAttempt: undefined,
              autoReconnectAt: undefined,
              autoReconnectCode: undefined,
            }
          : session),
      }
    case 'reconnect-failed':
      return {
        ...state,
        sessions: state.sessions.map((session) => session.id === action.sessionId
          ? { ...session, status: 'failed', reconnecting: false, lastError: action.message }
          : session),
      }
    case 'reconnect-scheduled':
      return {
        ...state,
        sessions: state.sessions.map((session) => session.id === action.sessionId ? {
          ...session,
          reconnecting: false,
          autoReconnectAttempt: action.attempt,
          autoReconnectAt: action.reconnectAt,
          autoReconnectCode: action.code,
        } : session),
      }
    case 'reconnect-cancelled':
      return {
        ...state,
        sessions: state.sessions.map((session) => session.id === action.sessionId ? {
          ...session,
          autoReconnectAt: undefined,
          autoReconnectCode: 'RECONNECT-NOT-ALLOWED',
        } : session),
      }
    case 'adopted': {
      const existingIds = new Set(state.sessions.map((s) => s.id))
      const incoming = action.sessions.filter((s) => !existingIds.has(s.id))
      if (incoming.length === 0) return state
      return {
        ...state,
        sessions: [...state.sessions, ...incoming],
        activeSessionId: state.activeSessionId ?? incoming[0].id,
      }
    }
    case 'released': {
      const remaining = state.sessions.filter((s) => s.id !== action.sessionId)
      return {
        ...state,
        sessions: remaining,
        activeSessionId: state.activeSessionId === action.sessionId ? remaining[0]?.id : state.activeSessionId,
      }
    }
  }
}

export function useSessionController(settings?: Pick<TerminalSettings, 'autoReconnectEnabled' | 'autoReconnectMaxAttempts' | 'autoReconnectBaseDelaySeconds' | 'keepaliveEnabled' | 'keepaliveSeconds'>) {
  const [state, dispatch] = useReducer(sessionReducer, initialSessionControllerState)
  const sessionsRef = useRef(state.sessions)
  const settingsRef = useRef(settings)
  const reconnectTimers = useRef(new Map<string, number>())
  sessionsRef.current = state.sessions
  settingsRef.current = settings

  const startSavedSession = useCallback(async (
    operationId: string,
    connectionId: string,
    temporarySecret: string | undefined,
    approval: HostKeyApproval,
    reconnectDraft: ConnectionDraft,
    keepalive: KeepaliveOptions,
  ) => {
    dispatch({ type: 'create-started' })
    try {
      const session = await connectSavedConnection(
        operationId,
        connectionId,
        temporarySecret,
        approval,
        keepalive,
      )
      dispatch({
        type: 'created',
        session: {
          ...session,
          reconnectSource: { kind: 'saved', connectionId, draft: reconnectDraft },
          reconnectGeneration: 0,
          reconnecting: false,
        },
      })
      return {
        ...session,
        reconnectSource: { kind: 'saved', connectionId, draft: reconnectDraft } as const,
        reconnectGeneration: 0,
        reconnecting: false,
      }
    } catch (error) {
      dispatch({ type: 'create-failed', message: normalizeCommandError(error).message })
      throw error
    }
  }, [])

  const startSession = useCallback(async (
    operationId: string,
    request: ConnectionRequest,
    approval: HostKeyApproval,
    reconnectDraft: ConnectionDraft,
  ) => {
    dispatch({ type: 'create-started' })
    try {
      const session = await connectSsh(operationId, request, approval)
      dispatch({
        type: 'created',
        session: {
          ...session,
          reconnectSource: { kind: 'request', draft: reconnectDraft },
          reconnectGeneration: 0,
          reconnecting: false,
        },
      })
      return {
        ...session,
        reconnectSource: { kind: 'request', draft: reconnectDraft } as const,
        reconnectGeneration: 0,
        reconnecting: false,
      }
    } catch (error) {
      dispatch({ type: 'create-failed', message: normalizeCommandError(error).message })
      throw error
    }
  }, [])

  const startLocalSession = useCallback(async (request: StartLocalSessionRequest) => {
    dispatch({ type: 'create-started' })
    try {
      const session = await startRuntimeLocalSession(request)
      const managed: ManagedSession = {
        ...session,
        backend: session.backend ?? 'localPty',
        reconnectSource: { kind: 'local', profileId: request.profileId, request },
        reconnectGeneration: 0,
        reconnecting: false,
      }
      dispatch({ type: 'created', session: managed })
      return managed
    } catch (error) {
      dispatch({ type: 'create-failed', message: normalizeCommandError(error).message })
      throw error
    }
  }, [])

  const startSerialSession = useCallback(async (request: StartSerialSessionRequest) => {
    dispatch({ type: 'create-started' })
    try {
      const session = await startRuntimeSerialSession(request)
      const managed: ManagedSession = {
        ...session,
        backend: session.backend ?? 'serial',
        reconnectSource: { kind: 'serial', profileId: request.profileId, request },
        reconnectGeneration: 0,
        reconnecting: false,
      }
      dispatch({ type: 'created', session: managed })
      return managed
    } catch (error) {
      dispatch({ type: 'create-failed', message: normalizeCommandError(error).message })
      throw error
    }
  }, [])

  const startContainerSession = useCallback(async (request: StartContainerSessionRequest) => {
    dispatch({ type: 'create-started' })
    try {
      const session = await startRuntimeContainerSession(request)
      const managed: ManagedSession = {
        ...session,
        backend: session.backend ?? 'localPty',
        reconnectSource: {
          kind: 'local',
          request: {
            title: session.title,
            columns: request.columns,
            rows: request.rows,
          },
        },
        reconnectGeneration: 0,
        reconnecting: false,
      }
      dispatch({ type: 'created', session: managed })
      return managed
    } catch (error) {
      dispatch({ type: 'create-failed', message: normalizeCommandError(error).message })
      throw error
    }
  }, [])

  const adoptDetachedSessions = useCallback((transfers: readonly DetachedSessionTransfer[]) => {
    const adopted: ManagedSession[] = transfers.map((item) => ({
      id: item.sessionId,
      title: item.title,
      backend: item.backend,
      status: item.status,
      startedAt: item.startedAt,
      reconnectSource: (item.reconnectSourceJson as SessionReconnectSource | undefined) ?? {
        kind: 'local',
        request: { title: item.title, columns: 100, rows: 30 },
      },
      reconnectGeneration: 0,
      reconnecting: false,
    }))
    dispatch({ type: 'adopted', sessions: adopted })
  }, [])

  const releaseSessionLocally = useCallback((sessionId: string) => {
    const timer = reconnectTimers.current.get(sessionId)
    if (timer) window.clearTimeout(timer)
    reconnectTimers.current.delete(sessionId)
    dispatch({ type: 'released', sessionId })
  }, [])

  const restartLocalSession = useCallback(async (sessionId: string, request: StartLocalSessionRequest) => {
    const timer = reconnectTimers.current.get(sessionId)
    if (timer) window.clearTimeout(timer)
    reconnectTimers.current.delete(sessionId)
    dispatch({ type: 'reconnect-started', sessionId })
    try {
      const session = await restartRuntimeLocalSession(sessionId, request)
      dispatch({ type: 'reconnected', sessionId, session: { ...session, backend: session.backend ?? 'localPty' } })
    } catch (error) {
      dispatch({ type: 'reconnect-failed', sessionId, message: normalizeCommandError(error).message })
      throw error
    }
  }, [])

  const closeSession = useCallback(async (sessionId: string) => {
    const timer = reconnectTimers.current.get(sessionId)
    if (timer) window.clearTimeout(timer)
    reconnectTimers.current.delete(sessionId)
    try {
      await closeRuntimeSession(sessionId)
    } catch (cause) {
      if (normalizeCommandError(cause).code !== 'SESSION-NOT-FOUND') throw cause
    }
    dispatch({ type: 'closed', sessionId })
  }, [])

  const scheduleAutoReconnect = useCallback((sessionId: string, attempt: number, reasonCode?: string) => {
    const session = sessionsRef.current.find((candidate) => candidate.id === sessionId)
    const currentSettings = settingsRef.current
    if (!session || session.reconnectSource.kind !== 'saved' || !currentSettings?.autoReconnectEnabled) return
    if (attempt > currentSettings.autoReconnectMaxAttempts) {
      dispatch({ type: 'reconnect-failed', sessionId, message: '自动重连已达到次数上限（RECONNECT-LIMIT-REACHED）' })
      return
    }
    const delaySeconds = Math.min(60, currentSettings.autoReconnectBaseDelaySeconds * (2 ** (attempt - 1)))
    const reconnectAt = new Date(Date.now() + delaySeconds * 1000).toISOString()
    dispatch({ type: 'reconnect-scheduled', sessionId, attempt, reconnectAt, code: reasonCode })
    const previous = reconnectTimers.current.get(sessionId)
    if (previous) window.clearTimeout(previous)
    reconnectTimers.current.set(sessionId, window.setTimeout(async () => {
      reconnectTimers.current.delete(sessionId)
      dispatch({ type: 'reconnect-started', sessionId })
      const latest = sessionsRef.current.find((candidate) => candidate.id === sessionId)
      const latestSettings = settingsRef.current
      if (!latest || latest.reconnectSource.kind !== 'saved' || !latestSettings?.autoReconnectEnabled) return
      try {
        const reconnected = await autoReconnectSavedConnection(
          crypto.randomUUID(), sessionId, latest.reconnectSource.connectionId,
          { enabled: latestSettings.keepaliveEnabled, seconds: latestSettings.keepaliveSeconds },
        )
        dispatch({ type: 'reconnected', sessionId, session: reconnected })
      } catch (cause) {
        const commandError = normalizeCommandError(cause)
        if (commandError.retryable) scheduleAutoReconnect(sessionId, attempt + 1, commandError.code)
        else dispatch({ type: 'reconnect-failed', sessionId, message: `${commandError.message}（${commandError.code}）` })
      }
    }, delaySeconds * 1000))
  }, [])

  const cancelAutoReconnect = useCallback((sessionId: string) => {
    const timer = reconnectTimers.current.get(sessionId)
    if (timer) window.clearTimeout(timer)
    reconnectTimers.current.delete(sessionId)
    dispatch({ type: 'reconnect-cancelled', sessionId })
  }, [])

  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    const activeTimers = reconnectTimers.current
    void listenToSessionStatus((payload) => {
      if (disposed) return
      dispatch({ type: 'status-changed', payload })
      if (payload.status === 'disconnected' && payload.retryable && !payload.intentional) {
        scheduleAutoReconnect(payload.sessionId, 1, payload.reasonCode)
      }
    }).then((cleanup) => { if (disposed) cleanup(); else unlisten = cleanup })
    return () => {
      disposed = true
      unlisten?.()
      activeTimers.forEach((timer) => window.clearTimeout(timer))
      activeTimers.clear()
    }
  }, [scheduleAutoReconnect])

  useEffect(() => {
    if (settings?.autoReconnectEnabled !== false) return
    reconnectTimers.current.forEach((timer, sessionId) => {
      window.clearTimeout(timer)
      dispatch({ type: 'reconnect-cancelled', sessionId })
    })
    reconnectTimers.current.clear()
  }, [settings?.autoReconnectEnabled])

  const activateSession = useCallback((sessionId: string) => {
    dispatch({ type: 'activated', sessionId })
  }, [])

  const reconnectSession = useCallback(async (
    sessionId: string,
    operationId: string,
    request: ConnectionRequest,
    approval: HostKeyApproval,
  ) => {
    const timer = reconnectTimers.current.get(sessionId)
    if (timer) window.clearTimeout(timer)
    reconnectTimers.current.delete(sessionId)
    dispatch({ type: 'reconnect-started', sessionId })
    try {
      const session = await reconnectSsh(operationId, sessionId, request, approval)
      dispatch({ type: 'reconnected', sessionId, session })
    } catch (error) {
      dispatch({ type: 'reconnect-failed', sessionId, message: normalizeCommandError(error).message })
      throw error
    }
  }, [])

  const reconnectSavedSession = useCallback(async (
    sessionId: string,
    operationId: string,
    connectionId: string,
    temporarySecret: string | undefined,
    approval: HostKeyApproval,
    keepalive: KeepaliveOptions,
  ) => {
    const timer = reconnectTimers.current.get(sessionId)
    if (timer) window.clearTimeout(timer)
    reconnectTimers.current.delete(sessionId)
    dispatch({ type: 'reconnect-started', sessionId })
    try {
      const session = await reconnectSavedConnection(
        operationId,
        sessionId,
        connectionId,
        temporarySecret,
        approval,
        keepalive,
      )
      dispatch({ type: 'reconnected', sessionId, session })
    } catch (error) {
      dispatch({ type: 'reconnect-failed', sessionId, message: normalizeCommandError(error).message })
      throw error
    }
  }, [])

  return {
    ...state,
    startSession,
    startSavedSession,
    startLocalSession,
    startSerialSession,
    startContainerSession,
    restartLocalSession,
    reconnectSession,
    reconnectSavedSession,
    closeSession,
    activateSession,
    cancelAutoReconnect,
    adoptDetachedSessions,
    releaseSessionLocally,
  }
}
