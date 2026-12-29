import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { open } from '@tauri-apps/plugin-dialog'
import { FitAddon } from '@xterm/addon-fit'
import { Terminal } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import type { CastRecordingData } from '../../domain/operations/types'
import { resolveTerminalTheme, type TerminalSettings } from '../../domain/terminal/settings'
import { normalizeCommandError, readCastRecording } from '../../lib/ipc'
import { buildCastTimeline, findSeekFrameIndex, formatPlaybackClock } from './castPlayer'

interface CastPlayerModalProps {
  open: boolean
  initialPath?: string
  settings: TerminalSettings
  onClose: () => void
}

export function CastPlayerModal({
  open: isOpen,
  initialPath,
  settings,
  onClose,
}: CastPlayerModalProps) {
  const containerRef = useRef<HTMLDivElement>(null)
  const terminalRef = useRef<Terminal | undefined>(undefined)
  const fitAddonRef = useRef<FitAddon | undefined>(undefined)

  const [recording, setRecording] = useState<CastRecordingData>()
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string>()
  const [playing, setPlaying] = useState(false)
  const [speed, setSpeed] = useState<0.5 | 1 | 2 | 4>(1)
  const [idleCap, setIdleCap] = useState(true)
  const [currentTime, setCurrentTime] = useState(0)

  const nextFrameIndexRef = useRef(0)
  const virtualTimeRef = useRef(0)

  const { frames, totalDuration } = useMemo(
    () => buildCastTimeline(recording?.events ?? [], idleCap ? 2 : undefined),
    [idleCap, recording?.events],
  )

  const loadFile = useCallback(async (path: string) => {
    setLoading(true)
    setError(undefined)
    setPlaying(false)
    try {
      const data = await readCastRecording(path)
      setRecording(data)
      nextFrameIndexRef.current = 0
      virtualTimeRef.current = 0
      setCurrentTime(0)
      setPlaying(true)
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    if (isOpen && initialPath) {
      void loadFile(initialPath)
    }
  }, [initialPath, isOpen, loadFile])

  useEffect(() => {
    if (!isOpen) {
      setPlaying(false)
      return
    }
    const container = containerRef.current
    if (!container) return

    const terminal = new Terminal({
      disableStdin: true,
      cursorBlink: false,
      cols: recording?.header.width ?? 80,
      rows: recording?.header.height ?? 24,
      fontFamily: settings.fontFamily,
      fontSize: settings.fontSize,
      lineHeight: settings.lineHeight,
      theme: resolveTerminalTheme(settings),
      scrollback: 10_000,
    })
    const fitAddon = new FitAddon()
    terminal.loadAddon(fitAddon)
    terminal.open(container)
    fitAddon.fit()
    terminalRef.current = terminal
    fitAddonRef.current = fitAddon

    return () => {
      terminal.dispose()
      terminalRef.current = undefined
      fitAddonRef.current = undefined
    }
  }, [isOpen, recording?.header.height, recording?.header.width, settings])

  const applyFrame = useCallback((term: Terminal, frame: (typeof frames)[number]) => {
    if (frame.kind === 'o') {
      term.write(frame.data)
    } else if (frame.kind === 'r') {
      const [colsText, rowsText] = frame.data.split('x')
      const cols = Number(colsText)
      const rows = Number(rowsText)
      if (Number.isInteger(cols) && Number.isInteger(rows) && cols > 0 && rows > 0) {
        term.resize(cols, rows)
      }
    }
  }, [])

  const seekTo = useCallback(
    (targetTime: number) => {
      const term = terminalRef.current
      if (!term) return
      const clamped = Math.max(0, Math.min(totalDuration, targetTime))
      term.reset()
      if (recording) {
        term.resize(recording.header.width, recording.header.height)
      }
      const targetIndex = findSeekFrameIndex(frames, clamped)
      for (let i = 0; i <= targetIndex; i += 1) {
        applyFrame(term, frames[i])
      }
      nextFrameIndexRef.current = targetIndex + 1
      virtualTimeRef.current = clamped
      setCurrentTime(clamped)
    },
    [applyFrame, frames, recording, totalDuration],
  )

  useEffect(() => {
    if (!isOpen || !playing || frames.length === 0) return
    let lastTick = performance.now()
    const timer = window.setInterval(() => {
      const term = terminalRef.current
      if (!term) return
      const now = performance.now()
      const dt = ((now - lastTick) / 1000) * speed
      lastTick = now
      const nextTime = Math.min(totalDuration, virtualTimeRef.current + dt)
      virtualTimeRef.current = nextTime

      while (
        nextFrameIndexRef.current < frames.length &&
        frames[nextFrameIndexRef.current].virtualTime <= nextTime
      ) {
        applyFrame(term, frames[nextFrameIndexRef.current])
        nextFrameIndexRef.current += 1
      }
      setCurrentTime(nextTime)
      if (nextFrameIndexRef.current >= frames.length && nextTime >= totalDuration) {
        setPlaying(false)
      }
    }, 33)

    return () => window.clearInterval(timer)
  }, [applyFrame, frames, isOpen, playing, speed, totalDuration])

  useEffect(() => {
    if (!isOpen) return
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        onClose()
      } else if (event.key === ' ' && document.activeElement?.tagName !== 'BUTTON') {
        event.preventDefault()
        if (frames.length > 0) {
          if (!playing && nextFrameIndexRef.current >= frames.length) {
            seekTo(0)
          }
          setPlaying((value) => !value)
        }
      }
    }
    window.addEventListener('keydown', handleKey)
    return () => window.removeEventListener('keydown', handleKey)
  }, [frames.length, isOpen, onClose, playing, seekTo])

  if (!isOpen) return null

  const chooseFile = async () => {
    const selected = await open({
      multiple: false,
      directory: false,
      filters: [{ name: 'asciinema v2 (.cast)', extensions: ['cast'] }],
    })
    const path = Array.isArray(selected) ? selected[0] : selected
    if (path) await loadFile(path)
  }

  return (
    <div className="dialog-backdrop" role="presentation" onClick={onClose}>
      <div
        className="dialog-card cast-player-modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="cast-player-title"
        onClick={(event) => event.stopPropagation()}
      >
        <header className="cast-player-header">
          <div>
            <span className="eyebrow">ASCIINEMA V2 PLAYER</span>
            <h2 id="cast-player-title">
              {recording?.header.title || '会话录制回放 (.cast)'}
            </h2>
            {recording && (
              <small>
                {recording.header.width}×{recording.header.height} · {recording.events.length} 事件 · {recording.path}
              </small>
            )}
          </div>
          <div className="cast-player-head-actions">
            <button type="button" className="secondary-button" onClick={() => void chooseFile()}>
              打开 .cast 文件
            </button>
            <button type="button" className="secondary-button" onClick={onClose} aria-label="关闭回放器">
              关闭
            </button>
          </div>
        </header>

        {error && <div className="inline-error" role="alert">{error}</div>}
        {loading && <div className="inline-warning" role="status">正在解析录制文件…</div>}

        <div className="cast-player-stage" ref={containerRef} />

        <footer className="cast-player-controls">
          <button
            type="button"
            className="primary-button"
            disabled={!recording || frames.length === 0}
            onClick={() => {
              if (!playing && nextFrameIndexRef.current >= frames.length) {
                seekTo(0)
              }
              setPlaying((value) => !value)
            }}
          >
            {playing ? '暂停' : '播放'}
          </button>
          <input
            type="range"
            min={0}
            max={totalDuration || 1}
            step={0.05}
            value={Math.min(currentTime, totalDuration || 1)}
            disabled={!recording}
            aria-label="回放进度"
            onChange={(event) => {
              setPlaying(false)
              seekTo(Number(event.target.value))
            }}
          />
          <span className="cast-clock">
            {formatPlaybackClock(currentTime)} / {formatPlaybackClock(totalDuration)}
          </span>
          <select
            aria-label="播放倍速"
            value={speed}
            onChange={(event) => setSpeed(Number(event.target.value) as 0.5 | 1 | 2 | 4)}
          >
            <option value={0.5}>0.5×</option>
            <option value={1}>1×</option>
            <option value={2}>2×</option>
            <option value={4}>4×</option>
          </select>
          <label className="cast-idle-toggle">
            <input
              type="checkbox"
              checked={idleCap}
              onChange={(event) => {
                setPlaying(false)
                setIdleCap(event.target.checked)
                nextFrameIndexRef.current = 0
                virtualTimeRef.current = 0
                setCurrentTime(0)
              }}
            />
            压缩空闲 (&gt;2s)
          </label>
        </footer>
      </div>
    </div>
  )
}
