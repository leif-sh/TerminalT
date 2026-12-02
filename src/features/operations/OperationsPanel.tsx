import { useEffect, useMemo, useState, type FormEvent } from 'react'
import { open } from '@tauri-apps/plugin-dialog'
import { useDialog } from '../../components/dialogContext'
import type { ManagedSession } from '../sessions/useSessionController'
import { parseParameters, renderQuickCommand, type QuickCommand, type QuickCommandSnapshot } from '../../domain/operations/types'
import { collectServerMetrics, loadQuickCommands, normalizeCommandError, saveQuickCommands, startTransfer, writeSession } from '../../lib/ipc'
import type { ServerMetricsSnapshot } from '../../domain/operations/types'

interface Props { sessions: ManagedSession[]; activeSessionId?: string; onClose: () => void }
type Section = 'commands' | 'broadcast' | 'monitor'

export function OperationsPanel({ sessions, activeSessionId, onClose }: Props) {
  const dialog = useDialog()
  const connected = sessions.filter((session) => session.status === 'connected')
  const [section, setSection] = useState<Section>('commands')
  const [snapshot, setSnapshot] = useState<QuickCommandSnapshot>({ schemaVersion: 1, groups: [{ id: 'default', name: '常用命令' }], commands: [] })
  const [query, setQuery] = useState('')
  const [editing, setEditing] = useState<QuickCommand>()
  const [selectedCommandId, setSelectedCommandId] = useState<string>()
  const [values, setValues] = useState<Record<string, string>>({})
  const [targets, setTargets] = useState<Set<string>>(() => new Set(activeSessionId ? [activeSessionId] : []))
  const [broadcast, setBroadcast] = useState('')
  const [remoteDirectory, setRemoteDirectory] = useState('/tmp')
  const [notice, setNotice] = useState<string>()
  const [error, setError] = useState<string>()
  useEffect(() => { void loadQuickCommands().then(setSnapshot).catch((cause) => setError(normalizeCommandError(cause).message)) }, [])
  useEffect(() => { if (activeSessionId) setTargets((current) => current.size ? current : new Set([activeSessionId])) }, [activeSessionId])
  const filtered = snapshot.commands.filter((command) => `${command.name} ${command.description ?? ''} ${command.command}`.toLowerCase().includes(query.toLowerCase()))
  const selected = snapshot.commands.find((command) => command.id === selectedCommandId)
  const selectedSessions = connected.filter((session) => targets.has(session.id))
  const persist = async (next: QuickCommandSnapshot) => { try { setSnapshot(await saveQuickCommands(next)); setEditing(undefined); setError(undefined) } catch (cause) { setError(normalizeCommandError(cause).message) } }
  const send = async (text: string, execute: boolean) => {
    if (selectedSessions.length === 0) { setError('请选择至少一个已连接目标（BROADCAST-NO-TARGETS）'); return }
    const results = await Promise.allSettled(selectedSessions.map((session) => writeSession(session.id, text + (execute ? '\r' : ''))))
    const succeeded = results.filter((result) => result.status === 'fulfilled').length
    setNotice(`${execute ? '已执行' : '已粘贴'}：${succeeded}/${results.length} 个目标${succeeded < results.length ? '（BROADCAST-PARTIAL-FAILURE）' : ''}`)
  }
  const runSelected = async (execute: boolean) => {
    if (!selected) return
    try { await send(renderQuickCommand(selected, values).text, execute) } catch (cause) { setError(cause instanceof Error ? cause.message : String(cause)) }
  }
  const sshSelectedSessions = selectedSessions.filter((session) => session.backend !== 'localPty')
  const distribute = async () => {
    const chosen = await open({ multiple: true, directory: false }); const paths = !chosen ? [] : Array.isArray(chosen) ? chosen : [chosen]
    if (!paths.length || !sshSelectedSessions.length) return
    const results = await Promise.allSettled(sshSelectedSessions.map((session) => startTransfer(session.id, 'upload', paths, remoteDirectory, 'overwrite')))
    setNotice(`分发任务：${results.filter((result) => result.status === 'fulfilled').length}/${results.length} 已入队`)
  }
  return <aside className="operations-panel" aria-label="运维工具">
    <header><div><span className="eyebrow">OPERATIONS</span><h2>运维工具</h2></div><button type="button" onClick={onClose} aria-label="关闭运维工具">×</button></header>
    <nav><button className={section === 'commands' ? 'active' : ''} onClick={() => setSection('commands')}>快速命令</button><button className={section === 'broadcast' ? 'active' : ''} onClick={() => setSection('broadcast')}>广播与分发</button><button className={section === 'monitor' ? 'active' : ''} onClick={() => setSection('monitor')}>服务器监控</button></nav>
    {(error || notice) && <div className={error ? 'operations-error' : 'operations-notice'}>{error ?? notice}</div>}
    <TargetPicker sessions={connected} selected={targets} onChange={setTargets} />
    {section === 'commands' && <div className="operations-body">
      <div className="command-search"><input value={query} onChange={(event) => setQuery(event.target.value)} placeholder="搜索命令" /><button onClick={() => setEditing(newCommand())}>新建</button></div>
      <div className="command-list">{filtered.map((command) => <button className={command.id === selectedCommandId ? 'active' : ''} key={command.id} onClick={() => { setSelectedCommandId(command.id); setValues({}) }}><strong>{command.name}</strong><code>{command.command}</code></button>)}</div>
      {selected && <div className="command-preview"><strong>参数与预览</strong>{selected.parameters.map((parameter) => <label key={parameter.key}>{parameter.label}<input type={parameter.secret ? 'password' : 'text'} value={values[parameter.key] ?? parameter.defaultValue ?? ''} onChange={(event) => setValues((current) => ({ ...current, [parameter.key]: event.target.value }))} /></label>)}<pre>{safePreview(selected, values)}</pre><div><button onClick={() => void navigator.clipboard.writeText(safePreview(selected, values))}>复制</button><button onClick={() => void runSelected(false)}>粘贴但不执行</button><button className="danger" onClick={() => void runSelected(true)}>立即执行</button><button onClick={() => setEditing(selected)}>编辑</button></div></div>}
    </div>}
    {section === 'broadcast' && <div className="operations-body broadcast-body"><div className="broadcast-warning"><strong>广播模式</strong><span>仅发送到上方明确选中的 {selectedSessions.length} 个连接；切换页面不会后台保留输入。</span></div><textarea value={broadcast} onChange={(event) => setBroadcast(event.target.value)} onKeyDown={(event) => { if (event.key === 'Escape') { event.preventDefault(); setBroadcast('') } }} placeholder="输入要广播的内容" /><div className="broadcast-actions"><button onClick={() => setBroadcast('')}>Escape · 退出</button><button onClick={() => { void dialog.confirm({ title: '确认发送中断信号', message: `向选中的 ${selectedSessions.length} 个目标同时发送 Ctrl+C？`, confirmLabel: '发送 Ctrl+C', danger: true }).then((ok) => { if (ok) void send('\u0003', false) }) }}>发送 Ctrl+C</button><button onClick={() => void send(broadcast, false)}>粘贴</button><button className="danger" onClick={() => void send(broadcast, true)}>发送并执行</button></div><div className="distribution"><strong>批量文件分发</strong><label>远端目录<input value={remoteDirectory} onChange={(event) => setRemoteDirectory(event.target.value)} /></label>{selectedSessions.length > sshSelectedSessions.length && <small className="operations-boundary-note">已自动跳过本地终端会话（仅支持向 {sshSelectedSessions.length} 个 SSH 会话分发文件）</small>}<button disabled={!sshSelectedSessions.length} onClick={() => void distribute()}>选择文件并分发</button></div></div>}
    {section === 'monitor' && <MonitorGrid sessions={selectedSessions} />}
    {editing && <CommandEditor command={editing} onCancel={() => setEditing(undefined)} onSave={(command) => void persist({ ...snapshot, commands: [...snapshot.commands.filter((item) => item.id !== command.id), command] })} onDelete={() => void persist({ ...snapshot, commands: snapshot.commands.filter((item) => item.id !== editing.id) })} />}
  </aside>
}

function TargetPicker({ sessions, selected, onChange }: { sessions: ManagedSession[]; selected: Set<string>; onChange: (value: Set<string>) => void }) {
  return <div className="target-picker"><span>目标 {selected.size}/{sessions.length}</span>{sessions.map((session) => <label key={session.id}><input type="checkbox" checked={selected.has(session.id)} onChange={() => { const next = new Set(selected); if (next.has(session.id)) next.delete(session.id); else next.add(session.id); onChange(next) }} />{session.title}{session.backend === 'localPty' && <em className="backend-chip">本地</em>}</label>)}</div>
}
function CommandEditor({ command, onCancel, onSave, onDelete }: { command: QuickCommand; onCancel: () => void; onSave: (value: QuickCommand) => void; onDelete: () => void }) {
  const [draft, setDraft] = useState(command); const parameters = useMemo(() => { try { return parseParameters(draft.command, draft.parameters) } catch { return draft.parameters } }, [draft.command, draft.parameters])
  const submit = (event: FormEvent) => { event.preventDefault(); try { onSave({ ...draft, parameters: parseParameters(draft.command, parameters), updatedAt: new Date().toISOString() }) } catch { return } }
  return <div className="operations-dialog-backdrop"><form className="operations-dialog" onSubmit={submit}><span className="eyebrow">QUICK COMMAND</span><h2>快速命令</h2><label>名称<input autoFocus value={draft.name} onChange={(event) => setDraft({ ...draft, name: event.target.value })} /></label><label>命令模板<textarea value={draft.command} onChange={(event) => setDraft({ ...draft, command: event.target.value })} placeholder="systemctl status ${service}" /></label>{parameters.map((parameter) => <div className="parameter-row" key={parameter.key}><span>{parameter.key}</span><label><input type="checkbox" checked={parameter.secret} onChange={(event) => setDraft({ ...draft, parameters: parameters.map((item) => item.key === parameter.key ? { ...item, secret: event.target.checked, defaultValue: event.target.checked ? undefined : item.defaultValue } : item) })} />秘密</label></div>)}<div><button type="button" className="danger" onClick={onDelete}>删除</button><button type="button" onClick={onCancel}>取消</button><button type="submit">保存</button></div></form></div>
}
function MonitorGrid({ sessions }: { sessions: ManagedSession[] }) {
  const sshSessions = useMemo(() => sessions.filter((session) => session.backend !== 'localPty'), [sessions])
  const [metrics, setMetrics] = useState<Record<string, ServerMetricsSnapshot>>({}); const [errors, setErrors] = useState<Record<string, string>>({})
  useEffect(() => { if (!sshSessions.length) return; let active = true; const collect = async () => { await Promise.all(sshSessions.slice(0, 20).map(async (session) => { try { const value = await collectServerMetrics(session.id); if (active) setMetrics((current) => ({ ...current, [session.id]: value })) } catch (cause) { if (active) setErrors((current) => ({ ...current, [session.id]: normalizeCommandError(cause).message })) } })) }; void collect(); const timer = window.setInterval(() => void collect(), 5000); return () => { active = false; window.clearInterval(timer) } }, [sshSessions])
  return <div className="monitor-grid">{sessions.length ? sessions.map((session) => {
    if (session.backend === 'localPty') {
      return <article key={session.id}><strong>{session.title} <em className="backend-chip">本地</em></strong><span>本地终端不支持远程服务器监控（仅适用于 SSH 会话）</span><small>LOCAL-PTY-UNSUPPORTED</small></article>
    }
    const value = metrics[session.id]; return <article key={session.id}><strong>{session.title}</strong>{value ? <><span>负载 {value.load?.map((item) => item.toFixed(2)).join(' / ') ?? '不可用'}</span><span>内存 {value.memory ? `${Math.round(value.memory.used / value.memory.total * 100)}%` : '不可用'}</span><small>运行 {value.uptimeSeconds ? Math.floor(value.uptimeSeconds / 3600) : 0} 小时 · 5 秒采集</small></> : <span>{errors[session.id] ?? '正在通过独立 exec 通道采集…'}</span>}</article>
  }) : <p>请选择已连接目标。</p>}</div>
}
function safePreview(command: QuickCommand, values: Record<string, string>): string { try { const result = renderQuickCommand(command, values); return result.secretValues.reduce((text, secret) => text.replaceAll(secret, '••••••'), result.text) } catch (cause) { return cause instanceof Error ? cause.message : String(cause) } }
function newCommand(): QuickCommand { return { id: crypto.randomUUID(), groupId: 'default', name: '', command: '', parameters: [], updatedAt: new Date().toISOString() } }
