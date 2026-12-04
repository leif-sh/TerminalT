import { describe, expect, it } from 'vitest'
import { initialConnectionDraft } from '../../domain/connection/types'
import {
  initialSessionControllerState,
  sessionReducer,
  type ManagedSession,
} from './useSessionController'

function session(id: string): ManagedSession {
  return {
    id,
    title: id,
    status: 'connected',
    startedAt: '2026-08-12T00:00:00.000Z',
    reconnectSource: {
      kind: 'request',
      draft: { ...initialConnectionDraft, name: id, host: 'example.com', username: 'user' },
    },
    reconnectGeneration: 0,
    reconnecting: false,
  }
}

describe('session reconnect state', () => {
  it('isolates reconnect state from other tabs', () => {
    const first = session('first')
    const second = session('second')
    const state = { ...initialSessionControllerState, sessions: [first, second], activeSessionId: 'first' }

    const reconnecting = sessionReducer(state, { type: 'reconnect-started', sessionId: 'first' })

    expect(reconnecting.sessions[0]).toMatchObject({
      id: 'first',
      status: 'connecting',
      reconnecting: true,
      reconnectGeneration: 1,
    })
    expect(reconnecting.sessions[1]).toEqual(second)
  })

  it('keeps the original tab identity and reconnect source after success', () => {
    const original = { ...session('stable-tab'), reconnectGeneration: 1, reconnecting: true }
    const state = { ...initialSessionControllerState, sessions: [original], activeSessionId: original.id }

    const reconnected = sessionReducer(state, {
      type: 'reconnected',
      sessionId: original.id,
      session: {
        id: 'stable-tab',
        title: 'new shell',
        status: 'connected',
        startedAt: '2026-08-12T01:00:00.000Z',
      },
    })

    expect(reconnected.sessions[0]).toMatchObject({
      id: 'stable-tab',
      title: 'new shell',
      status: 'connected',
      reconnectGeneration: 1,
      reconnecting: false,
      reconnectSource: original.reconnectSource,
    })
  })

  it('tracks bounded auto reconnect scheduling without changing another session', () => {
    const first = session('first')
    const second = session('second')
    const state = { ...initialSessionControllerState, sessions: [first, second], activeSessionId: 'first' }
    const scheduled = sessionReducer(state, {
      type: 'reconnect-scheduled', sessionId: 'first', attempt: 2,
      reconnectAt: '2026-08-12T00:00:04.000Z', code: 'NETWORK-DISCONNECTED',
    })
    expect(scheduled.sessions[0]).toMatchObject({ autoReconnectAttempt: 2, autoReconnectCode: 'NETWORK-DISCONNECTED' })
    expect(scheduled.sessions[1]).toEqual(second)
  })

  it('tracks local pty sessions and preserves local backend on restart', () => {
    const localSession: ManagedSession = {
      id: 'local-1',
      title: 'PowerShell 7',
      status: 'connected',
      startedAt: '2026-12-02T00:00:00.000Z',
      backend: 'localPty',
      reconnectSource: {
        kind: 'local',
        profileId: 'detected-pwsh',
        request: { profileId: 'detected-pwsh', columns: 80, rows: 24 },
      },
      reconnectGeneration: 0,
      reconnecting: false,
    }
    const created = sessionReducer(initialSessionControllerState, { type: 'created', session: localSession })
    const restarting = sessionReducer(created, { type: 'reconnect-started', sessionId: 'local-1' })
    expect(restarting.sessions[0]).toMatchObject({ backend: 'localPty', status: 'connecting', reconnectGeneration: 1 })
    const restarted = sessionReducer(restarting, {
      type: 'reconnected',
      sessionId: 'local-1',
      session: { id: 'local-1', title: 'PowerShell 7', status: 'connected', startedAt: '2026-12-02T00:01:00.000Z', backend: 'localPty' },
    })
    expect(restarted.sessions[0]).toMatchObject({ backend: 'localPty', status: 'connected', reconnectGeneration: 1, reconnecting: false })
  })

  it('tracks serial sessions and supports adopting/releasing detached sessions without closing', () => {
    const serialSession: ManagedSession = {
      id: 'serial-1',
      title: 'COM3 (115200)',
      status: 'connected',
      startedAt: '2026-12-04T00:00:00.000Z',
      backend: 'serial',
      reconnectSource: {
        kind: 'serial',
        request: { portName: 'COM3', baudRate: 115200, dataBits: 'eight', stopBits: 'one', parity: 'none', flowControl: 'none' },
      },
      reconnectGeneration: 0,
      reconnecting: false,
    }
    const adopted = sessionReducer(initialSessionControllerState, { type: 'adopted', sessions: [serialSession] })
    expect(adopted.sessions).toHaveLength(1)
    expect(adopted.sessions[0].backend).toBe('serial')
    const released = sessionReducer(adopted, { type: 'released', sessionId: 'serial-1' })
    expect(released.sessions).toHaveLength(0)
  })
})
