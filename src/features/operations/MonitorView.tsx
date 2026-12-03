import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useDialog } from '../../components/dialogContext'
import {
  formatByteRate,
  formatBytes,
  formatUptime,
  type ProcessSignal,
  type RemoteProcessEntry,
  type ServerMetricsSnapshot,
} from '../../domain/operations/types'
import {
  collectServerMetrics,
  listRemoteProcesses,
  normalizeCommandError,
  signalRemoteProcess,
} from '../../lib/ipc'
import type { ManagedSession } from '../sessions/useSessionController'
import { SparklineChart } from './SparklineChart'

interface MonitorViewProps {
  sessions: ManagedSession[]
}

interface MetricHistory {
  cpu: number[]
  mem: number[]
  netKbps: number[]
}

const HISTORY_LIMIT = 30

export function MonitorView({ sessions }: MonitorViewProps) {
  const dialog = useDialog()
  const sshSessions = useMemo(
    () => sessions.filter((session) => session.backend !== 'localPty'),
    [sessions],
  )
  const sshSessionIdsKey = useMemo(
    () => sshSessions.map((session) => session.id).join(','),
    [sshSessions],
  )

  const [metrics, setMetrics] = useState<Record<string, ServerMetricsSnapshot>>({})
  const [history, setHistory] = useState<Record<string, MetricHistory>>({})
  const [errors, setErrors] = useState<Record<string, string>>({})
  const [expandedCores, setExpandedCores] = useState<Set<string>>(() => new Set())

  const [processSessionId, setProcessSessionId] = useState<string>()
  const [processes, setProcesses] = useState<RemoteProcessEntry[]>([])
  const [processTotal, setProcessTotal] = useState(0)
  const [processLoading, setProcessLoading] = useState(false)
  const [processError, setProcessError] = useState<string>()
  const [processFilter, setProcessFilter] = useState('')
  const [processSort, setProcessSort] = useState<'cpu' | 'mem' | 'pid'>('cpu')

  const pendingFollowupTimer = useRef<number | undefined>(undefined)

  useEffect(() => {
    if (sshSessions.length === 0) return
    let active = true

    const pollAll = async () => {
      let needsQuickFollowup = false
      await Promise.all(
        sshSessions.slice(0, 20).map(async (session) => {
          try {
            const snap = await collectServerMetrics(session.id)
            if (!active) return
            if (snap.cpu?.sampleMode === 'pending') {
              needsQuickFollowup = true
            }
            setMetrics((current) => ({ ...current, [session.id]: snap }))
            setErrors((current) => {
              if (!current[session.id]) return current
              const next = { ...current }
              delete next[session.id]
              return next
            })
            setHistory((current) => {
              const prev = current[session.id] ?? { cpu: [], mem: [], netKbps: [] }
              const cpuVal = snap.cpu?.totalPercent ?? prev.cpu[prev.cpu.length - 1] ?? 0
              const memVal = snap.memory && snap.memory.total > 0
                ? (snap.memory.used / snap.memory.total) * 100
                : 0
              const totalNetBytesPerSec = snap.networks.reduce(
                (sum, iface) => sum + iface.rxBytesPerSec + iface.txBytesPerSec,
                0,
              )
              const netVal = totalNetBytesPerSec / 1024
              return {
                ...current,
                [session.id]: {
                  cpu: [...prev.cpu, cpuVal].slice(-HISTORY_LIMIT),
                  mem: [...prev.mem, memVal].slice(-HISTORY_LIMIT),
                  netKbps: [...prev.netKbps, netVal].slice(-HISTORY_LIMIT),
                },
              }
            })
          } catch (cause) {
            if (!active) return
            setErrors((current) => ({
              ...current,
              [session.id]: normalizeCommandError(cause).message,
            }))
          }
        }),
      )

      if (active && needsQuickFollowup) {
        window.clearTimeout(pendingFollowupTimer.current)
        pendingFollowupTimer.current = window.setTimeout(() => {
          if (active) void pollAll()
        }, 1200)
      }
    }

    void pollAll()
    const interval = window.setInterval(() => {
      void pollAll()
    }, 5000)

    return () => {
      active = false
      window.clearInterval(interval)
      window.clearTimeout(pendingFollowupTimer.current)
    }
  }, [sshSessionIdsKey, sshSessions])

  const loadProcesses = useCallback(async (sessionId: string) => {
    setProcessSessionId(sessionId)
    setProcessLoading(true)
    setProcessError(undefined)
    try {
      const list = await listRemoteProcesses(sessionId, 150)
      setProcesses(list.processes)
      setProcessTotal(list.totalCount)
    } catch (cause) {
      setProcessError(normalizeCommandError(cause).message)
    } finally {
      setProcessLoading(false)
    }
  }, [])

  const sendSignal = async (session: ManagedSession, proc: RemoteProcessEntry, signal: ProcessSignal) => {
    const confirmed = await dialog.confirm({
      title: `向进程 PID ${proc.pid} 发送 ${signal}`,
      eyebrow: 'PROCESS SIGNAL',
      message: `确认向主机“${session.title}”上的进程 ${proc.command} (PID ${proc.pid}, 用户 ${proc.user}) 发送 SIG${signal}？`,
      codePreview: proc.args || proc.command,
      confirmLabel: signal === 'KILL' ? '强制终止 (SIGKILL)' : `发送 SIG${signal}`,
      danger: true,
    })
    if (!confirmed) return
    try {
      await signalRemoteProcess(session.id, proc.pid, signal)
      await loadProcesses(session.id)
    } catch (cause) {
      setProcessError(normalizeCommandError(cause).message)
    }
  }

  const visibleProcesses = useMemo(() => {
    const q = processFilter.trim().toLowerCase()
    const filtered = q
      ? processes.filter((p) =>
          `${p.pid} ${p.user} ${p.command} ${p.args}`.toLowerCase().includes(q),
        )
      : processes
    return [...filtered].sort((a, b) => {
      if (processSort === 'mem') return b.memoryPercent - a.memoryPercent || b.rssBytes - a.rssBytes
      if (processSort === 'pid') return a.pid - b.pid
      return b.cpuPercent - a.cpuPercent || b.rssBytes - a.rssBytes
    })
  }, [processFilter, processSort, processes])

  const activeProcessSession = sshSessions.find((s) => s.id === processSessionId)

  return (
    <div className="monitor-view">
      <div className="monitor-cards">
        {sessions.length === 0 ? (
          <p className="monitor-empty">请选择至少一个已连接目标。</p>
        ) : (
          sessions.map((session) => {
            if (session.backend === 'localPty') {
              return (
                <article className="monitor-card monitor-card-unsupported" key={session.id}>
                  <header>
                    <strong>
                      {session.title} <em className="backend-chip">本地</em>
                    </strong>
                    <span className="monitor-platform-badge">LOCAL</span>
                  </header>
                  <span className="monitor-note">本地终端不支持远程服务器监控（仅适用于 SSH 会话）</span>
                  <small>LOCAL-PTY-UNSUPPORTED</small>
                </article>
              )
            }

            const snap = metrics[session.id]
            const hist = history[session.id]
            const err = errors[session.id]
            const memPct = snap?.memory && snap.memory.total > 0
              ? (snap.memory.used / snap.memory.total) * 100
              : undefined
            const netMax = Math.max(10, ...(hist?.netKbps ?? [10]))
            const coresExpanded = expandedCores.has(session.id)

            return (
              <article className="monitor-card" key={session.id}>
                <header>
                  <div>
                    <strong>{snap?.system?.hostname || session.title}</strong>
                    <small>
                      {snap?.system?.osName ?? 'SSH 主机'}
                      {snap?.system?.kernel ? ` · ${snap.system.kernel}` : ''}
                      {snap?.system?.ipAddresses?.length ? ` · ${snap.system.ipAddresses[0]}` : ''}
                    </small>
                  </div>
                  <div className="monitor-card-badges">
                    {snap && <span className="monitor-platform-badge">{snap.platform.toUpperCase()}</span>}
                    <button
                      type="button"
                      className={processSessionId === session.id ? 'active' : undefined}
                      onClick={() => void loadProcesses(session.id)}
                    >
                      进程
                    </button>
                  </div>
                </header>

                {!snap ? (
                  <p className={err ? 'monitor-error-text' : 'monitor-note'}>
                    {err ?? '正在通过独立 exec 通道采集多维度指标…'}
                  </p>
                ) : (
                  <>
                    <div className="monitor-kpis">
                      <div>
                        <span>CPU</span>
                        <strong>
                          {snap.cpu
                            ? snap.cpu.sampleMode === 'pending'
                              ? '采样中…'
                              : `${snap.cpu.totalPercent.toFixed(1)}%`
                            : '不可用'}
                        </strong>
                        {snap.cpu?.userPercent !== undefined && (
                          <small>
                            user {snap.cpu.userPercent.toFixed(1)}% · sys {(snap.cpu.systemPercent ?? 0).toFixed(1)}%
                          </small>
                        )}
                      </div>
                      <div>
                        <span>内存</span>
                        <strong>{memPct !== undefined ? `${memPct.toFixed(1)}%` : '不可用'}</strong>
                        {snap.memory && (
                          <small>
                            {formatBytes(snap.memory.used)} / {formatBytes(snap.memory.total)}
                          </small>
                        )}
                      </div>
                      <div>
                        <span>负载 / 运行</span>
                        <strong>{snap.load ? snap.load.map((v) => v.toFixed(2)).join(' ') : '不可用'}</strong>
                        <small>运行 {formatUptime(snap.uptimeSeconds)}</small>
                      </div>
                    </div>

                    {hist && (
                      <div className="monitor-sparklines">
                        <SparklineChart label="CPU 趋势" values={hist.cpu} max={100} color="#5f8cff" unit="%" />
                        <SparklineChart label="内存趋势" values={hist.mem} max={100} color="#32d7a8" unit="%" />
                        <SparklineChart label="网络吞吐" values={hist.netKbps} max={netMax} color="#fbbf24" unit=" KB/s" />
                      </div>
                    )}

                    {snap.cpu && snap.cpu.corePercents.length > 0 && (
                      <div className="monitor-subsection">
                        <button
                          type="button"
                          className="monitor-collapse-btn"
                          onClick={() => {
                            setExpandedCores((curr) => {
                              const next = new Set(curr)
                              if (next.has(session.id)) next.delete(session.id)
                              else next.add(session.id)
                              return next
                            })
                          }}
                        >
                          {coresExpanded ? '▾' : '▸'} {snap.cpu.corePercents.length} 核心明细
                        </button>
                        {coresExpanded && (
                          <div className="core-bars">
                            {snap.cpu.corePercents.map((pct, idx) => (
                              <div className="core-bar-row" key={idx}>
                                <span>CPU{idx}</span>
                                <div className="bar-track">
                                  <i style={{ width: `${Math.min(100, pct)}%` }} />
                                </div>
                                <strong>{pct.toFixed(0)}%</strong>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    )}

                    {snap.disks.length > 0 && (
                      <div className="monitor-subsection">
                        <div className="monitor-subhead">
                          <span>磁盘挂载</span>
                          {snap.diskIo && (
                            <small>
                              读 {formatByteRate(snap.diskIo.readBytesPerSec)} · 写 {formatByteRate(snap.diskIo.writeBytesPerSec)}
                            </small>
                          )}
                        </div>
                        <div className="monitor-list-compact">
                          {snap.disks.slice(0, 5).map((disk) => (
                            <div className="disk-row" key={disk.mountPoint}>
                              <span title={disk.filesystem}>{disk.mountPoint}</span>
                              <div className="bar-track">
                                <i
                                  className={disk.usagePercent >= 90 ? 'danger' : disk.usagePercent >= 75 ? 'warn' : undefined}
                                  style={{ width: `${Math.min(100, disk.usagePercent)}%` }}
                                />
                              </div>
                              <small>
                                {disk.usagePercent.toFixed(0)}% ({formatBytes(disk.availableBytes)} 可用)
                              </small>
                            </div>
                          ))}
                        </div>
                      </div>
                    )}

                    {snap.networks.length > 0 && (
                      <div className="monitor-subsection">
                        <div className="monitor-subhead">
                          <span>网卡吞吐</span>
                        </div>
                        <div className="monitor-list-compact">
                          {snap.networks.slice(0, 4).map((iface) => (
                            <div className="net-row" key={iface.name}>
                              <strong>{iface.name}</strong>
                              <span>↓ {formatByteRate(iface.rxBytesPerSec)}</span>
                              <span>↑ {formatByteRate(iface.txBytesPerSec)}</span>
                            </div>
                          ))}
                        </div>
                      </div>
                    )}

                    {err && <small className="monitor-error-text">{err}</small>}
                  </>
                )}
              </article>
            )
          })
        )}
      </div>

      {activeProcessSession && (
        <section className="process-drawer" aria-label="进程管理">
          <header>
            <div>
              <strong>{activeProcessSession.title} · 进程列表</strong>
              <small>展示前 {processes.length} / 总计 {processTotal} 个进程（按需加载）</small>
            </div>
            <div>
              <button type="button" onClick={() => void loadProcesses(activeProcessSession.id)} disabled={processLoading}>
                {processLoading ? '刷新中…' : '刷新'}
              </button>
              <button type="button" onClick={() => setProcessSessionId(undefined)}>
                收起
              </button>
            </div>
          </header>
          <div className="process-toolbar">
            <input
              value={processFilter}
              onChange={(event) => setProcessFilter(event.target.value)}
              placeholder="筛选 PID / 用户 / 命令"
            />
            <select
              aria-label="进程排序"
              value={processSort}
              onChange={(event) => setProcessSort(event.target.value as 'cpu' | 'mem' | 'pid')}
            >
              <option value="cpu">按 CPU%</option>
              <option value="mem">按内存%</option>
              <option value="pid">按 PID</option>
            </select>
          </div>
          {processError && <div className="operations-error">{processError}</div>}
          <div className="process-table">
            {visibleProcesses.map((proc) => (
              <div className="process-row" key={proc.pid}>
                <span className="pid">#{proc.pid}</span>
                <span className="user">{proc.user}</span>
                <span className="cmd" title={proc.args || proc.command}>
                  {proc.command}
                </span>
                <span className="stat">
                  {proc.cpuPercent.toFixed(1)}% · {formatBytes(proc.rssBytes)}
                </span>
                <div className="proc-actions">
                  <button
                    type="button"
                    disabled={proc.pid < 2}
                    title={proc.pid < 2 ? '受保护的系统关键进程' : '发送 SIGTERM'}
                    onClick={() => void sendSignal(activeProcessSession, proc, 'TERM')}
                  >
                    TERM
                  </button>
                  <button
                    type="button"
                    className="danger"
                    disabled={proc.pid < 2}
                    title={proc.pid < 2 ? '受保护的系统关键进程' : '发送 SIGKILL'}
                    onClick={() => void sendSignal(activeProcessSession, proc, 'KILL')}
                  >
                    KILL
                  </button>
                </div>
              </div>
            ))}
            {!processLoading && visibleProcesses.length === 0 && (
              <p className="monitor-empty">无匹配进程。</p>
            )}
          </div>
        </section>
      )}
    </div>
  )
}
