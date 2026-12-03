import type { CastRecordingEvent } from '../../domain/operations/types'

export interface CastTimelineFrame {
  index: number
  originalTime: number
  virtualTime: number
  kind: string
  data: string
}

export function buildCastTimeline(
  events: CastRecordingEvent[],
  idleTimeLimitSeconds?: number,
): { frames: CastTimelineFrame[]; totalDuration: number } {
  const cap = idleTimeLimitSeconds && idleTimeLimitSeconds > 0 ? idleTimeLimitSeconds : Number.POSITIVE_INFINITY
  const frames: CastTimelineFrame[] = []
  let prevOriginal = 0
  let virtualTime = 0

  for (let i = 0; i < events.length; i += 1) {
    const evt = events[i]
    const delta = Math.max(0, evt.time - prevOriginal)
    virtualTime += Math.min(delta, cap)
    prevOriginal = evt.time
    frames.push({
      index: i,
      originalTime: evt.time,
      virtualTime,
      kind: evt.kind,
      data: evt.data,
    })
  }

  return { frames, totalDuration: virtualTime }
}

export function findSeekFrameIndex(frames: CastTimelineFrame[], targetVirtualTime: number): number {
  let lastIndex = -1
  for (let i = 0; i < frames.length; i += 1) {
    if (frames[i].virtualTime <= targetVirtualTime) {
      lastIndex = i
    } else {
      break
    }
  }
  return lastIndex
}

export function formatPlaybackClock(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds))
  const mins = Math.floor(total / 60)
  const secs = total % 60
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`
}
