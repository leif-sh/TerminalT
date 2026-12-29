import { useEffect, useMemo, useRef, useState } from 'react'
import { FitAddon } from '@xterm/addon-fit'
import { SearchAddon } from '@xterm/addon-search'
import { Unicode11Addon } from '@xterm/addon-unicode11'
import { WebLinksAddon } from '@xterm/addon-web-links'
import { Terminal, type IDecoration, type IMarker } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { useDialog } from '../../components/dialogContext'
import type { SessionState } from '../../domain/session/types'
import {
  compileHighlightRules,
  findHighlightMatches,
  mapRangeToTerminalColumns,
} from '../../domain/terminal/highlights'
import { resolveTerminalTheme, type TerminalSettings } from '../../domain/terminal/settings'
import { matchesShortcut, RESERVED_SHELL_SHORTCUTS, formatKeyboardEventToShortcut } from '../../domain/terminal/shortcuts'
import { listenToSessionOutput, openExternalUrl, resizeSession, writeSession } from '../../lib/ipc'
import { parseOsc7Path } from '../sftp/osc7'

interface TerminalViewProps {
  session: SessionState
  active: boolean
  settings: TerminalSettings
  onReconnect: () => void
  onCancelAutoReconnect?: () => void
  onRemoteCwdChange?: (path: string) => void
  syncBroadcastActive?: boolean
  syncBroadcastCount?: number
  onSyncInput?: (data: string) => void
  onExitSyncBroadcast?: () => void
  activeLoggingLabel?: string
  onTerminalNotification?: (notice: {
    sessionId: string
    kind: 'bell' | 'task-done'
    durationSeconds?: number
  }) => void
  onRegisterScrollbackExporter?: (sessionId: string, exporter?: () => string) => void
  onDimensionsChange?: (sessionId: string, columns: number, rows: number) => void
}

interface SearchResult {
  index: number
  count: number
}

interface ContextMenuPosition {
  x: number
  y: number
}

const MIN_FONT_SIZE = 10
const MAX_FONT_SIZE = 36
const MAX_ACTIVE_DECORATIONS = 400
const BELL_COOLDOWN_MS = 3000
const TASK_SETTLE_IDLE_MS = 2500

interface TrackedDecoration {
  decoration: IDecoration
  marker: IMarker
}

export function TerminalView({
  session,
  active,
  settings,
  onReconnect,
  onCancelAutoReconnect,
  onRemoteCwdChange,
  syncBroadcastActive = false,
  syncBroadcastCount = 0,
  onSyncInput,
  onExitSyncBroadcast,
  activeLoggingLabel,
  onTerminalNotification,
  onRegisterScrollbackExporter,
  onDimensionsChange,
}: TerminalViewProps) {
  const dialog = useDialog()
  const dialogRef = useRef(dialog)
  dialogRef.current = dialog
  const onRemoteCwdChangeRef = useRef(onRemoteCwdChange)
  onRemoteCwdChangeRef.current = onRemoteCwdChange
  const syncBroadcastActiveRef = useRef(syncBroadcastActive)
  syncBroadcastActiveRef.current = syncBroadcastActive
  const onSyncInputRef = useRef(onSyncInput)
  onSyncInputRef.current = onSyncInput
  const onExitSyncBroadcastRef = useRef(onExitSyncBroadcast)
  onExitSyncBroadcastRef.current = onExitSyncBroadcast
  const onTerminalNotificationRef = useRef(onTerminalNotification)
  onTerminalNotificationRef.current = onTerminalNotification
  const onRegisterScrollbackExporterRef = useRef(onRegisterScrollbackExporter)
  onRegisterScrollbackExporterRef.current = onRegisterScrollbackExporter
  const onDimensionsChangeRef = useRef(onDimensionsChange)
  onDimensionsChangeRef.current = onDimensionsChange

  const compiledRules = useMemo(
    () => compileHighlightRules(settings.highlightRules),
    [settings.highlightRules],
  )
  const compiledRulesRef = useRef(compiledRules)
  compiledRulesRef.current = compiledRules

  const trackedDecorationsRef = useRef<TrackedDecoration[]>([])
  const lastHighlightedLineRef = useRef(0)
  const lastBellAtRef = useRef(0)
  const commandStartedAtRef = useRef<number | undefined>(undefined)
  const sawOutputSinceCommandRef = useRef(false)
  const taskSettleTimerRef = useRef<number | undefined>(undefined)

  const containerRef = useRef<HTMLDivElement>(null)
  const terminalRef = useRef<Terminal | undefined>(undefined)
  const fitAddonRef = useRef<FitAddon | undefined>(undefined)
  const searchAddonRef = useRef<SearchAddon | undefined>(undefined)
  const statusRef = useRef(session.status)
  const settingsRef = useRef(settings)
  const initialSettingsRef = useRef(settings)

  const [searchOpen, setSearchOpen] = useState(false)
  const [query, setQuery] = useState('')
  const [caseSensitive, setCaseSensitive] = useState(false)
  const [regex, setRegex] = useState(false)
  const [wholeWord, setWholeWord] = useState(false)
  const [searchError, setSearchError] = useState<string>()
  const [searchResult, setSearchResult] = useState<SearchResult>({ index: -1, count: 0 })
  const [pendingPaste, setPendingPaste] = useState<string>()
  const [contextMenu, setContextMenu] = useState<ContextMenuPosition>()
  const [fontOffset, setFontOffset] = useState(0)
  const fontOffsetRef = useRef(0)
  const [, setClock] = useState(0)

  statusRef.current = session.status
  settingsRef.current = settings
  fontOffsetRef.current = fontOffset

  const effectiveFontSize = clampFontSize(settings.fontSize + fontOffset)
  const resolvedTheme = resolveTerminalTheme(settings)

  const adjustZoom = (delta: number) => {
    setFontOffset((current) => {
      const base = settingsRef.current.fontSize
      const nextSize = clampFontSize(base + current + delta)
      return nextSize - base
    })
  }

  useEffect(() => {
    const container = containerRef.current
    if (!container) return
    const initialSettings = initialSettingsRef.current

    const terminal = new Terminal({
      allowProposedApi: true,
      convertEol: false,
      cursorBlink: initialSettings.cursorBlink,
      cursorStyle: initialSettings.cursorStyle,
      fontFamily: initialSettings.fontFamily,
      fontSize: clampFontSize(initialSettings.fontSize + fontOffsetRef.current),
      lineHeight: initialSettings.lineHeight,
      scrollback: initialSettings.scrollback,
      theme: resolveTerminalTheme(initialSettings),
    })
    const fitAddon = new FitAddon()
    const searchAddon = new SearchAddon()
    const unicodeAddon = new Unicode11Addon()
    const webLinksAddon = new WebLinksAddon((_event, uri) => {
      if (!isAllowedExternalUrl(uri)) return
      void dialogRef.current.confirmWithExtra({
        title: '打开外部链接',
        eyebrow: 'EXTERNAL LINK',
        message: '确认在系统默认浏览器中打开终端输出的外部链接？请先核对地址。',
        codePreview: uri,
        confirmLabel: '在浏览器打开',
        extraActionLabel: '复制链接',
        cancelLabel: '取消',
      }).then((choice) => {
        if (choice === true) {
          void openExternalUrl(uri).catch((error) => {
            void dialogRef.current.alert({
              title: '无法打开链接',
              message: error instanceof Error ? error.message : '链接格式无效或系统无法打开',
            })
          })
        } else if (choice === 'extra') {
          void navigator.clipboard.writeText(uri)
        }
      })
    })
    terminal.loadAddon(fitAddon)
    terminal.loadAddon(searchAddon)
    terminal.loadAddon(unicodeAddon)
    terminal.unicode.activeVersion = '11'
    terminal.loadAddon(webLinksAddon)
    terminal.open(container)

    let disposed = false
    let webglAddon: { dispose: () => void } | undefined
    let webglDisposed = false
    void import('@xterm/addon-webgl')
      .then(({ WebglAddon }) => {
        if (disposed) return
        try {
          const addon = new WebglAddon()
          addon.onContextLoss(() => {
            if (!webglDisposed) {
              webglDisposed = true
              addon.dispose()
              webglAddon = undefined
            }
          })
          terminal.loadAddon(addon)
          webglAddon = addon
        } catch {
          webglAddon = undefined
        }
      })
      .catch(() => undefined)

    terminalRef.current = terminal
    fitAddonRef.current = fitAddon
    searchAddonRef.current = searchAddon

    let resizeTimer: number | undefined
    const resize = () => {
      window.clearTimeout(resizeTimer)
      resizeTimer = window.setTimeout(() => {
        fitAddon.fit()
        onDimensionsChangeRef.current?.(session.id, terminal.cols, terminal.rows)
        void resizeSession(session.id, { columns: terminal.cols, rows: terminal.rows })
      }, 100)
    }
    const observer = new ResizeObserver(resize)
    observer.observe(container)
    resize()

    const clearTrackedDecorations = () => {
      for (const item of trackedDecorationsRef.current) {
        item.decoration.dispose()
        item.marker.dispose()
      }
      trackedDecorationsRef.current = []
      lastHighlightedLineRef.current = 0
    }

    const applyHighlights = (fromLine?: number) => {
      const rules = compiledRulesRef.current
      if (rules.length === 0) return
      const buffer = terminal.buffer.active
      if (buffer.type !== 'normal') return
      const startLine = Math.max(
        fromLine ?? lastHighlightedLineRef.current,
        Math.max(0, buffer.length - 400),
      )
      const cursorAbsLine = buffer.baseY + buffer.cursorY
      for (let lineIdx = startLine; lineIdx < buffer.length; lineIdx += 1) {
        const line = buffer.getLine(lineIdx)
        if (!line) continue
        const text = line.translateToString(true)
        if (!text) continue
        const matches = findHighlightMatches(text, rules)
        if (matches.length === 0) continue
        for (const m of matches) {
          const cols = mapRangeToTerminalColumns(line, m.start, m.length)
          if (!cols) continue
          const marker = terminal.registerMarker(lineIdx - cursorAbsLine)
          if (!marker || marker.line < 0) continue
          const decoration = terminal.registerDecoration({
            marker,
            x: cols.x,
            width: cols.width,
            foregroundColor: m.foreground,
            backgroundColor: m.background,
            layer: 'bottom',
          })
          if (!decoration) {
            marker.dispose()
            continue
          }
          trackedDecorationsRef.current.push({ decoration, marker })
          while (trackedDecorationsRef.current.length > MAX_ACTIVE_DECORATIONS) {
            const oldest = trackedDecorationsRef.current.shift()
            oldest?.decoration.dispose()
            oldest?.marker.dispose()
          }
        }
      }
      lastHighlightedLineRef.current = buffer.length
    }

    let highlightTimer: number | undefined
    const scheduleHighlights = () => {
      if (compiledRulesRef.current.length === 0) return
      if (highlightTimer !== undefined) return
      highlightTimer = window.setTimeout(() => {
        highlightTimer = undefined
        applyHighlights()
      }, 80)
    }

    const completeLongTaskIfEligible = () => {
      const startedAt = commandStartedAtRef.current
      if (!startedAt) return
      commandStartedAtRef.current = undefined
      sawOutputSinceCommandRef.current = false
      window.clearTimeout(taskSettleTimerRef.current)
      taskSettleTimerRef.current = undefined
      if (!settingsRef.current.longTaskNotificationEnabled) return
      const elapsedSeconds = Math.floor((Date.now() - startedAt) / 1000)
      if (elapsedSeconds >= settingsRef.current.longTaskThresholdSeconds) {
        onTerminalNotificationRef.current?.({
          sessionId: session.id,
          kind: 'task-done',
          durationSeconds: elapsedSeconds,
        })
      }
    }

    const inputDisposable = terminal.onData((input) => {
      if (statusRef.current !== 'connected') return
      if (input.includes('\r') || input.includes('\n')) {
        commandStartedAtRef.current = Date.now()
        sawOutputSinceCommandRef.current = false
        window.clearTimeout(taskSettleTimerRef.current)
      }
      if (syncBroadcastActiveRef.current && onSyncInputRef.current) {
        onSyncInputRef.current(input)
      } else {
        void writeSession(session.id, input)
      }
    })
    const writeParsedDisposable = terminal.onWriteParsed(() => {
      scheduleHighlights()
      if (commandStartedAtRef.current) {
        sawOutputSinceCommandRef.current = true
        window.clearTimeout(taskSettleTimerRef.current)
        taskSettleTimerRef.current = window.setTimeout(() => {
          if (sawOutputSinceCommandRef.current) {
            completeLongTaskIfEligible()
          }
        }, TASK_SETTLE_IDLE_MS)
      }
    })
    const bellDisposable = terminal.onBell(() => {
      if (!settingsRef.current.bellNotificationEnabled) return
      const now = Date.now()
      if (now - lastBellAtRef.current < BELL_COOLDOWN_MS) return
      lastBellAtRef.current = now
      onTerminalNotificationRef.current?.({
        sessionId: session.id,
        kind: 'bell',
      })
    })
    const selectionDisposable = terminal.onSelectionChange(() => {
      if (settingsRef.current.copyOnSelect && terminal.hasSelection()) {
        void copySelection(terminal)
      }
    })
    const searchDisposable = searchAddon.onDidChangeResults((result) => {
      setSearchResult({ index: result.resultIndex, count: result.resultCount })
    })
    const osc7Disposable = terminal.parser.registerOscHandler(7, (data) => {
      const next = parseOsc7Path(data)
      if (next) onRemoteCwdChangeRef.current?.(next)
      return false
    })
    const osc133Disposable = terminal.parser.registerOscHandler(133, (data) => {
      if (data.startsWith('D')) {
        completeLongTaskIfEligible()
      }
      return false
    })

    onRegisterScrollbackExporterRef.current?.(session.id, () => extractScrollbackText(terminal))

    terminal.attachCustomKeyEventHandler((event) => {
      if (event.type !== 'keydown') return true
      if (event.key === 'Escape' && syncBroadcastActiveRef.current) {
        onExitSyncBroadcastRef.current?.()
        return false
      }
      const key = event.key.toLowerCase()
      if (event.ctrlKey && event.shiftKey && key === 'c') {
        void copySelection(terminal)
        return false
      }
      if (event.ctrlKey && !event.shiftKey && !event.altKey && key === 'c' && terminal.hasSelection()) {
        void copySelection(terminal)
        return false
      }
      if (event.ctrlKey && event.shiftKey && key === 'v') {
        void readClipboardForPaste(terminal, setPendingPaste)
        return false
      }
      if (event.ctrlKey && !event.shiftKey && !event.altKey && key === 'f') {
        setSearchOpen(true)
        return false
      }
      if (event.ctrlKey && !event.altKey && (event.key === '+' || event.key === '=')) {
        adjustZoom(1)
        return false
      }
      if (event.ctrlKey && !event.altKey && event.key === '-') {
        adjustZoom(-1)
        return false
      }
      if (event.ctrlKey && !event.altKey && !event.shiftKey && event.key === '0') {
        setFontOffset(0)
        return false
      }
      if (shouldYieldShortcutToWorkspace(event, settingsRef.current)) {
        return false
      }
      return true
    })

    let unlisten: (() => void) | undefined
    void listenToSessionOutput((payload) => {
      if (payload.sessionId === session.id && !disposed) terminal.write(new Uint8Array(payload.data))
    }).then((cleanup) => {
      if (disposed) cleanup()
      else unlisten = cleanup
    })

    return () => {
      disposed = true
      window.clearTimeout(resizeTimer)
      window.clearTimeout(highlightTimer)
      window.clearTimeout(taskSettleTimerRef.current)
      onRegisterScrollbackExporterRef.current?.(session.id, undefined)
      clearTrackedDecorations()
      unlisten?.()
      inputDisposable.dispose()
      writeParsedDisposable.dispose()
      bellDisposable.dispose()
      selectionDisposable.dispose()
      searchDisposable.dispose()
      osc7Disposable.dispose()
      osc133Disposable.dispose()
      observer.disconnect()
      if (webglAddon && !webglDisposed) {
        webglDisposed = true
        webglAddon.dispose()
      }
      terminal.dispose()
      terminalRef.current = undefined
      fitAddonRef.current = undefined
      searchAddonRef.current = undefined
    }
  }, [session.id])

  useEffect(() => {
    const terminal = terminalRef.current
    if (!terminal) return
    for (const item of trackedDecorationsRef.current) {
      item.decoration.dispose()
      item.marker.dispose()
    }
    trackedDecorationsRef.current = []
    lastHighlightedLineRef.current = 0
    if (compiledRules.length === 0) return
    const buffer = terminal.buffer.active
    if (buffer.type !== 'normal') return
    const startLine = Math.max(0, buffer.length - 400)
    const cursorAbsLine = buffer.baseY + buffer.cursorY
    for (let lineIdx = startLine; lineIdx < buffer.length; lineIdx += 1) {
      const line = buffer.getLine(lineIdx)
      if (!line) continue
      const text = line.translateToString(true)
      if (!text) continue
      const matches = findHighlightMatches(text, compiledRules)
      for (const m of matches) {
        const cols = mapRangeToTerminalColumns(line, m.start, m.length)
        if (!cols) continue
        const marker = terminal.registerMarker(lineIdx - cursorAbsLine)
        if (!marker || marker.line < 0) continue
        const decoration = terminal.registerDecoration({
          marker,
          x: cols.x,
          width: cols.width,
          foregroundColor: m.foreground,
          backgroundColor: m.background,
          layer: 'bottom',
        })
        if (!decoration) {
          marker.dispose()
          continue
        }
        trackedDecorationsRef.current.push({ decoration, marker })
        while (trackedDecorationsRef.current.length > MAX_ACTIVE_DECORATIONS) {
          const oldest = trackedDecorationsRef.current.shift()
          oldest?.decoration.dispose()
          oldest?.marker.dispose()
        }
      }
    }
    lastHighlightedLineRef.current = buffer.length
  }, [compiledRules])

  useEffect(() => {
    const terminal = terminalRef.current
    if (!terminal) return
    terminal.options.fontFamily = settings.fontFamily
    terminal.options.fontSize = effectiveFontSize
    terminal.options.lineHeight = settings.lineHeight
    terminal.options.cursorStyle = settings.cursorStyle
    terminal.options.cursorBlink = settings.cursorBlink
    terminal.options.scrollback = settings.scrollback
    terminal.options.theme = resolveTerminalTheme(settings)
    fitAddonRef.current?.fit()
    void resizeSession(session.id, { columns: terminal.cols, rows: terminal.rows })
  }, [session.id, settings, effectiveFontSize])

  useEffect(() => {
    if (!session.reconnectGeneration) return
    terminalRef.current?.write(
      '\r\n\u001b[38;2;95;140;255m──────── 正在建立新会话 ────────\u001b[0m\r\n',
    )
  }, [session.reconnectGeneration])

  useEffect(() => {
    if (!session.autoReconnectAt) return
    const timer = window.setInterval(() => setClock((value) => value + 1), 250)
    return () => window.clearInterval(timer)
  }, [session.autoReconnectAt])

  useEffect(() => {
    if (active && !searchOpen) terminalRef.current?.focus()
  }, [active, searchOpen])

  useEffect(() => {
    if (!searchOpen || !query) {
      searchAddonRef.current?.clearDecorations()
      setSearchResult({ index: -1, count: 0 })
      setSearchError(undefined)
      return
    }
    try {
      searchAddonRef.current?.findNext(query, searchOptions(caseSensitive, regex, wholeWord, true))
      setSearchError(undefined)
    } catch {
      setSearchResult({ index: -1, count: 0 })
      setSearchError('正则表达式无效')
    }
  }, [caseSensitive, query, regex, searchOpen, wholeWord])

  const findNext = () => {
    if (!query) return
    try {
      searchAddonRef.current?.findNext(query, searchOptions(caseSensitive, regex, wholeWord))
      setSearchError(undefined)
    } catch {
      setSearchError('正则表达式无效')
    }
  }

  const findPrevious = () => {
    if (!query) return
    try {
      searchAddonRef.current?.findPrevious(query, searchOptions(caseSensitive, regex, wholeWord))
      setSearchError(undefined)
    } catch {
      setSearchError('正则表达式无效')
    }
  }

  const paste = (text: string) => {
    if (statusRef.current === 'connected') {
      if (syncBroadcastActiveRef.current && onSyncInputRef.current) {
        onSyncInputRef.current(text)
      } else {
        terminalRef.current?.paste(text)
      }
    }
    setPendingPaste(undefined)
    setContextMenu(undefined)
  }
  const requestPaste = () => {
    const terminal = terminalRef.current
    setContextMenu(undefined)
    if (terminal) void readClipboardForPaste(terminal, setPendingPaste)
  }
  const closeSearch = () => {
    setSearchOpen(false)
    setSearchError(undefined)
    searchAddonRef.current?.clearDecorations()
    window.setTimeout(() => terminalRef.current?.focus())
  }

  return (
    <section
      className={`terminal-pane terminal-theme-${settings.theme}`}
      style={{ backgroundColor: resolvedTheme.background }}
    >
      {fontOffset !== 0 && (
        <button
          type="button"
          className="terminal-zoom-badge"
          onClick={() => setFontOffset(0)}
          title="点击重置为设置字号 (Ctrl+0)"
        >
          {effectiveFontSize}px · 重置
        </button>
      )}
      {activeLoggingLabel && (
        <div className="terminal-recording-badge" role="status">
          <i aria-hidden="true" />
          {activeLoggingLabel}
        </div>
      )}
      {searchOpen && (
        <div className="terminal-search" role="search">
          <input
            autoFocus
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Escape') closeSearch()
              else if (event.key === 'Enter') {
                event.preventDefault()
                if (event.shiftKey) findPrevious()
                else findNext()
              }
            }}
            placeholder="查找终端内容"
            aria-label="查找终端内容"
          />
          <span className={searchError ? 'search-error' : undefined}>
            {searchError ?? (searchResult.count ? `${searchResult.index + 1}/${searchResult.count}` : '无匹配')}
          </span>
          <button type="button" onClick={findPrevious} aria-label="上一个匹配">↑</button>
          <button type="button" onClick={findNext} aria-label="下一个匹配">↓</button>
          <button
            className={caseSensitive ? 'active' : ''}
            type="button"
            title="区分大小写"
            onClick={() => setCaseSensitive((value) => !value)}
            aria-pressed={caseSensitive}
          >Aa</button>
          <button
            className={wholeWord ? 'active' : ''}
            type="button"
            title="整词匹配"
            onClick={() => setWholeWord((value) => !value)}
            aria-pressed={wholeWord}
          >ab</button>
          <button
            className={regex ? 'active' : ''}
            type="button"
            title="正则表达式"
            onClick={() => setRegex((value) => !value)}
            aria-pressed={regex}
          >.*</button>
          <button type="button" onClick={closeSearch} aria-label="关闭搜索">×</button>
        </div>
      )}
      {session.status !== 'connected' && (
        <div className="terminal-disconnected" role="status">
          <strong>{session.reconnecting ? '正在重新启动' : session.autoReconnectAt ? `自动重连 ${session.autoReconnectAttempt ?? 1}` : session.status === 'failed' ? '连接失败' : session.backend === 'localPty' ? '本地终端已退出' : '会话已断开'}</strong>
          <span>{session.reconnecting ? (session.backend === 'localPty' ? '正在启动新的本地 ConPTY Shell…' : '正在创建全新的 SSH session、PTY 和 Shell…') : session.autoReconnectAt ? `${Math.max(0, Math.ceil((Date.parse(session.autoReconnectAt) - Date.now()) / 1000))} 秒后重试 · ${session.autoReconnectCode ?? 'NETWORK-DISCONNECTED'}` : session.lastError ?? session.disconnectReason ?? (session.backend === 'localPty' ? '本地 Shell 进程已结束' : '远端会话不可用')}</span>
          {!session.reconnecting && <div>{session.autoReconnectAt && onCancelAutoReconnect && <button type="button" onClick={onCancelAutoReconnect}>取消自动重连</button>}<button type="button" onClick={onReconnect}>{session.backend === 'localPty' ? '重新启动' : '立即重试'}</button></div>}
        </div>
      )}
      <div
        ref={containerRef}
        className="terminal-view"
        role="application"
        aria-label={`${session.title} 终端`}
        onWheel={(event) => {
          if (!event.ctrlKey) return
          event.preventDefault()
          adjustZoom(event.deltaY < 0 ? 1 : -1)
        }}
        onMouseDown={(event) => {
          if (event.button === 1 && settingsRef.current.middleClickPaste) {
            event.preventDefault()
          }
        }}
        onAuxClick={(event) => {
          if (event.button === 1 && settingsRef.current.middleClickPaste && statusRef.current === 'connected') {
            event.preventDefault()
            requestPaste()
          }
        }}
        onContextMenu={(event) => {
          event.preventDefault()
          if (settingsRef.current.rightClickAction === 'paste' && statusRef.current === 'connected') {
            requestPaste()
            return
          }
          setContextMenu({ x: event.clientX, y: event.clientY })
        }}
        onPointerDown={() => setContextMenu(undefined)}
      />
      {contextMenu && (
        <div className="terminal-context-menu" style={{ left: contextMenu.x, top: contextMenu.y }} role="menu">
          <button type="button" role="menuitem" disabled={!terminalRef.current?.hasSelection()} onClick={() => { if (terminalRef.current) void copySelection(terminalRef.current); setContextMenu(undefined) }}>复制</button>
          <button type="button" role="menuitem" disabled={session.status !== 'connected'} onClick={requestPaste}>粘贴</button>
          <button type="button" role="menuitem" onClick={() => { terminalRef.current?.selectAll(); setContextMenu(undefined) }}>全选</button>
          <button type="button" role="menuitem" onClick={() => { terminalRef.current?.clear(); setContextMenu(undefined) }}>清屏</button>
        </div>
      )}
      {pendingPaste !== undefined && (
        <div className="paste-confirm-backdrop" role="presentation">
          <div className="paste-confirm" role="alertdialog" aria-modal="true" aria-labelledby={`paste-title-${session.id}`}>
            <span className="eyebrow">PASTE PROTECTION</span>
            <h2 id={`paste-title-${session.id}`}>
              {syncBroadcastActive
                ? `确认广播粘贴到 ${syncBroadcastCount} 个窗格？`
                : session.backend === 'localPty'
                  ? '确认粘贴到本地终端？'
                  : '确认粘贴到远端？'}
            </h2>
            <p>
              {syncBroadcastActive
                ? `内容包含多行或超过 1,000 个字符，且当前处于同步键入广播模式，将同时写入 ${syncBroadcastCount} 个已勾选窗格。`
                : session.backend === 'localPty'
                  ? '内容包含多行或超过 1,000 个字符，粘贴后可能立即在本地 Shell 中执行。'
                  : '内容包含多行或超过 1,000 个字符，粘贴后可能立即在远端执行。'}
            </p>
            <pre>{pendingPaste.slice(0, 4_000)}{pendingPaste.length > 4_000 ? '\n…（预览已截断）' : ''}</pre>
            <div>
              <button className="secondary-button" type="button" onClick={() => setPendingPaste(undefined)}>取消</button>
              <button className="danger-button" type="button" onClick={() => paste(pendingPaste)}>仍然粘贴</button>
            </div>
          </div>
        </div>
      )}
    </section>
  )
}

function clampFontSize(value: number): number {
  return Math.min(MAX_FONT_SIZE, Math.max(MIN_FONT_SIZE, value))
}

function isAllowedExternalUrl(uri: string): boolean {
  try {
    const parsed = new URL(uri)
    return parsed.protocol === 'http:' || parsed.protocol === 'https:'
  } catch {
    return false
  }
}

function shouldYieldShortcutToWorkspace(event: KeyboardEvent, settings: TerminalSettings): boolean {
  const formatted = formatKeyboardEventToShortcut(event)
  if (!formatted) return false
  if (settings.terminalPriorityShortcuts && RESERVED_SHELL_SHORTCUTS.has(formatted)) {
    return false
  }
  const bindings = Object.values(settings.shortcuts)
  if (!bindings.some((binding) => matchesShortcut(event, binding))) return false
  if (settings.terminalPriorityShortcuts && !event.shiftKey && !event.altKey) {
    return matchesShortcut(event, settings.shortcuts.commandPalette)
      || matchesShortcut(event, settings.shortcuts.cycleTab)
  }
  return true
}

function searchOptions(caseSensitive: boolean, regex: boolean, wholeWord: boolean, incremental = false) {
  return {
    caseSensitive,
    regex,
    wholeWord,
    incremental,
    decorations: {
      matchBackground: '#284c78',
      matchOverviewRuler: '#5f8cff',
      activeMatchBackground: '#a76714',
      activeMatchColorOverviewRuler: '#fbbf24',
    },
  }
}

async function copySelection(terminal: Terminal): Promise<void> {
  const selection = terminal.getSelection()
  if (selection) await navigator.clipboard.writeText(selection)
}

async function readClipboardForPaste(
  terminal: Terminal,
  setPendingPaste: (value: string) => void,
): Promise<void> {
  const text = await navigator.clipboard.readText()
  if (!text) return
  if (text.includes('\n') || text.includes('\r') || text.length > 1_000) setPendingPaste(text)
  else terminal.paste(text)
}

function extractScrollbackText(terminal: Terminal): string {
  const buffer = terminal.buffer.active
  const lines: string[] = []
  for (let i = 0; i < buffer.length; i += 1) {
    const line = buffer.getLine(i)
    if (!line) continue
    const text = line.translateToString(true)
    if (line.isWrapped && lines.length > 0) {
      lines[lines.length - 1] += text
    } else {
      lines.push(text)
    }
  }
  while (lines.length > 0 && lines[lines.length - 1] === '') {
    lines.pop()
  }
  return lines.join('\n')
}
