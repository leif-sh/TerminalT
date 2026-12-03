import { useMemo, useRef, useState } from 'react'
import { useDialog } from '../../components/dialogContext'
import type {
  BatchExecResult,
  QuickCommand,
  RemoteExecStatus,
} from '../../domain/operations/types'
import {
  batchExecRemoteCommands,
  cancelOperation,
  normalizeCommandError,
} from '../../lib/ipc'
import type { ManagedSession } from '../sessions/useSessionController'

interface BatchExecViewProps {
  selectedSessions: ManagedSession[]
  quickCommands: QuickCommand[]
}

const STATUS_LABEL: Record<RemoteExecStatus, string> = {
  succeeded: '成功',
  failed: '失败',
  'timed-out': '超时',
  disconnected: '已断开',
  unsupported: '不支持',
  cancelled: '已取消',
}

export function BatchExecView({ selectedSessions, quickCommands }: BatchExecViewProps) {
  const dialog = useDialog()
  const sshSessions = useMemo(
    () => selectedSessions.filter((session) => session.backend !== 'localPty'),
    [selectedSessions],
  )

  const [command, setCommand] = useState('')
  const [timeoutSeconds, setTimeoutSeconds] = useState(30)
  const [running, setRunning] = useState(false)
  const [result, setResult] = useState<BatchExecResult>()
  const [filter, setFilter] = useState<'all' | 'succeeded' | 'failed'>('all')
  const [expandedHosts, setExpandedHosts] = useState<Set<string>>(() => new Set())
  const [error, setError] = useState<string>()
  const currentOpRef = useRef<string | undefined>(undefined)

  const sessionTitleById = useMemo(
    () => new Map(selectedSessions.map((session) => [session.id, session.title])),
    [selectedSessions],
  )

  const execute = async () => {
    const trimmed = command.trim()
    if (!trimmed) {
      setError('请输入要并行执行的非交互命令或脚本')
      return
    }
    if (sshSessions.length === 0) {
      setError('请至少选择一个已连接的 SSH 会话')
      return
    }
    if (sshSessions.length > 1) {
      const ok = await dialog.confirm({
        title: `并行执行至 ${sshSessions.length} 台主机`,
        eyebrow: 'BATCH EXEC',
        message: `将通过独立 SSH exec 通道在 ${sshSessions.length} 个会话并行执行该命令（超时 ${timeoutSeconds}s）。`,
        codePreview: trimmed.slice(0, 600),
        confirmLabel: '确认并行执行',
        danger: true,
      })
      if (!ok) return
    }

    const operationId = crypto.randomUUID()
    currentOpRef.current = operationId
    setRunning(true)
    setError(undefined)
    try {
      const batch = await batchExecRemoteCommands({
        operationId,
        sessionIds: sshSessions.map((session) => session.id),
        command: trimmed,
        timeoutSeconds,
      })
      setResult(batch)
      const failedIds = batch.results
        .filter((item) => item.status !== 'succeeded')
        .map((item) => item.sessionId)
      setExpandedHosts(new Set(failedIds.length > 0 ? failedIds : batch.results.slice(0, 3).map((r) => r.sessionId)))
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      currentOpRef.current = undefined
      setRunning(false)
    }
  }

  const cancel = async () => {
    if (!currentOpRef.current) return
    await cancelOperation(currentOpRef.current).catch(() => undefined)
  }

  const visibleResults = useMemo(() => {
    if (!result) return []
    if (filter === 'succeeded') return result.results.filter((r) => r.status === 'succeeded')
    if (filter === 'failed') return result.results.filter((r) => r.status !== 'succeeded')
    return result.results
  }, [filter, result])

  return (
    <div className="operations-body batch-exec-body">
      <div className="batch-exec-header">
        <span>目标：{sshSessions.length} 台 SSH 主机</span>
        {selectedSessions.length > sshSessions.length && (
          <small className="operations-boundary-note">
            已自动跳过 {selectedSessions.length - sshSessions.length} 个本地终端会话
          </small>
        )}
      </div>

      {quickCommands.length > 0 && (
        <label className="batch-template-picker">
          填充快速命令模板
          <select
            value=""
            onChange={(event) => {
              const found = quickCommands.find((item) => item.id === event.target.value)
              if (found) setCommand(found.command)
            }}
          >
            <option value="">选择模板…</option>
            {quickCommands.map((item) => (
              <option key={item.id} value={item.id}>
                {item.name}
              </option>
            ))}
          </select>
        </label>
      )}

      <textarea
        value={command}
        onChange={(event) => setCommand(event.target.value)}
        placeholder="输入非交互 SSH exec 命令或脚本（例如：uname -a && uptime）"
        rows={4}
      />

      <div className="batch-exec-controls">
        <label>
          超时
          <select
            aria-label="批量执行超时"
            value={timeoutSeconds}
            onChange={(event) => setTimeoutSeconds(Number(event.target.value))}
          >
            <option value={5}>5 秒</option>
            <option value={15}>15 秒</option>
            <option value={30}>30 秒</option>
            <option value={60}>60 秒</option>
            <option value={120}>120 秒</option>
          </select>
        </label>
        {running ? (
          <button type="button" className="danger" onClick={() => void cancel()}>
            取消执行
          </button>
        ) : (
          <button
            type="button"
            className="danger"
            disabled={sshSessions.length === 0 || !command.trim()}
            onClick={() => void execute()}
          >
            并行执行 ({sshSessions.length})
          </button>
        )}
      </div>

      {error && <div className="operations-error">{error}</div>}

      {result && (
        <div className="batch-exec-summary">
          <div className="batch-summary-counts">
            <span>总计 {result.total}</span>
            <span className="ok">成功 {result.succeeded}</span>
            <span className={result.failed > 0 ? 'fail' : undefined}>失败 {result.failed}</span>
            <small>{result.durationMs} ms</small>
          </div>
          <div className="batch-filter-pills">
            <button type="button" className={filter === 'all' ? 'active' : undefined} onClick={() => setFilter('all')}>
              全部
            </button>
            <button type="button" className={filter === 'succeeded' ? 'active' : undefined} onClick={() => setFilter('succeeded')}>
              成功
            </button>
            <button type="button" className={filter === 'failed' ? 'active' : undefined} onClick={() => setFilter('failed')}>
              失败
            </button>
          </div>
        </div>
      )}

      <div className="batch-result-list">
        {visibleResults.map((item) => {
          const expanded = expandedHosts.has(item.sessionId)
          const title = sessionTitleById.get(item.sessionId) ?? item.sessionId
          return (
            <article className={`batch-result-card status-${item.status}`} key={item.sessionId}>
              <button
                type="button"
                className="batch-result-toggle"
                onClick={() => {
                  setExpandedHosts((curr) => {
                    const next = new Set(curr)
                    if (next.has(item.sessionId)) next.delete(item.sessionId)
                    else next.add(item.sessionId)
                    return next
                  })
                }}
              >
                <span>{expanded ? '▾' : '▸'} {title}</span>
                <span className="batch-result-meta">
                  <em className={`exec-badge exec-${item.status}`}>{STATUS_LABEL[item.status]}</em>
                  {item.exitCode !== undefined && <small>exit {item.exitCode}</small>}
                  <small>{item.durationMs}ms</small>
                </span>
              </button>

              {expanded && (
                <div className="batch-result-output">
                  {item.errorMessage && (
                    <div className="batch-host-error">
                      {item.errorMessage} {item.errorCode ? `(${item.errorCode})` : ''}
                    </div>
                  )}
                  {item.stdout && (
                    <div>
                      <div className="output-label">
                        <span>stdout</span>
                        <button type="button" onClick={() => void navigator.clipboard.writeText(item.stdout)}>
                          复制
                        </button>
                      </div>
                      <pre>{item.stdout}</pre>
                    </div>
                  )}
                  {item.stderr && (
                    <div>
                      <div className="output-label">
                        <span>stderr</span>
                        <button type="button" onClick={() => void navigator.clipboard.writeText(item.stderr)}>
                          复制
                        </button>
                      </div>
                      <pre className="stderr">{item.stderr}</pre>
                    </div>
                  )}
                  {!item.stdout && !item.stderr && !item.errorMessage && (
                    <small className="monitor-note">无输出</small>
                  )}
                  {item.truncated && (
                    <small className="operations-boundary-note">输出超过单节点上限，已截断。</small>
                  )}
                </div>
              )}
            </article>
          )
        })}
      </div>
    </div>
  )
}
