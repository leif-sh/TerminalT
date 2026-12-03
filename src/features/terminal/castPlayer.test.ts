import { describe, expect, it } from 'vitest'
import { buildCastTimeline, findSeekFrameIndex, formatPlaybackClock } from './castPlayer'

describe('cast playback timeline helpers', () => {
  const events = [
    { time: 0.5, kind: 'o', data: 'first\r\n' },
    { time: 10.5, kind: 'o', data: 'after-idle\r\n' },
    { time: 11.0, kind: 'r', data: '120x40' },
  ]

  it('clamps idle gaps when idle cap is enabled and preserves exact timing otherwise', () => {
    const uncapped = buildCastTimeline(events)
    expect(uncapped.totalDuration).toBe(11.0)
    expect(uncapped.frames.map((f) => f.virtualTime)).toEqual([0.5, 10.5, 11.0])

    const capped = buildCastTimeline(events, 2)
    expect(capped.totalDuration).toBe(3.0)
    expect(capped.frames.map((f) => f.virtualTime)).toEqual([0.5, 2.5, 3.0])
  })

  it('finds accurate seek indices and formats clocks', () => {
    const { frames } = buildCastTimeline(events, 2)
    expect(findSeekFrameIndex(frames, 0.2)).toBe(-1)
    expect(findSeekFrameIndex(frames, 0.5)).toBe(0)
    expect(findSeekFrameIndex(frames, 2.7)).toBe(1)
    expect(findSeekFrameIndex(frames, 3.0)).toBe(2)

    expect(formatPlaybackClock(0)).toBe('00:00')
    expect(formatPlaybackClock(125)).toBe('02:05')
  })
})
