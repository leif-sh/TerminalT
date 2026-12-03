import { useEffect, useMemo, useState, type FormEvent } from 'react'
import { open, save } from '@tauri-apps/plugin-dialog'
import { useDialog } from '../../components/dialogContext'
import type { ConnectionAssetSnapshot } from '../../domain/connection/types'
import type { ManagedSession } from '../sessions/useSessionController'
import {
  filterQuickCommandsForHost,
  parseParameters,
  renderQuickCommand,
  type QuickCommand,
  type QuickCommandGroup,
  type QuickCommandSnapshot,
} from '../../domain/operations/types'
import {
  exportQuickCommands,
  importQuickCommands,
  loadQuickCommands,
  normalizeCommandError,
  saveQuickCommands,
  startTransfer,
  writeSession,
} from '../../lib/ipc'
import { BatchExecView } from './BatchExecView'
import { MonitorView } from './MonitorView'

interface Props {
  sessions: ManagedSession[]
  activeSessionId?: string
  activeConnectionId?: string
  assets?: ConnectionAssetSnapshot
  onQuickCommandsChanged?: (snapshot: QuickCommandSnapshot) => void
  onClose: () => void
}

type Section = 'commands' | 'broadcast' | 'batch' | 'monitor'

export function OperationsPanel({
  sessions,
  activeSessionId,
  activeConnectionId,
  assets,
  onQuickCommandsChanged,
  onClose,
}: Props) {
  const dialog = useDialog()
  const connected = sessions.filter((session) => session.status === 'connected')
  const [section, setSection] = useState<Section>('commands')
  const [snapshot, setSnapshot] = useState<QuickCommandSnapshot>({
    schemaVersion: 2,
    groups: [{ id: 'default', name: '常用命令' }],
    commands: [],
  })
  const [selectedGroupId, setSelectedGroupId] = useState<string>('all')
  const [hostScopeOnly, setHostScopeOnly] = useState(false)
  const [groupFormMode, setGroupFormMode] = useState<'create' | 'rename'>()
  const [groupNameInput, setGroupNameInput] = useState('')
  const [query, setQuery] = useState('')
  const [editing, setEditing] = useState<QuickCommand>()
  const [selectedCommandId, setSelectedCommandId] = useState<string>()
  const [values, setValues] = useState<Record<string, string>>({})
  const [targets, setTargets] = useState<Set<string>>(() => new Set(activeSessionId ? [activeSessionId] : []))
  const [broadcast, setBroadcast] = useState('')
  const [remoteDirectory, setRemoteDirectory] = useState('/tmp')
  const [notice, setNotice] = useState<string>()
  const [error, setError] = useState<string>()

  useEffect(() => {
    void loadQuickCommands()
      .then((loaded) => {
        setSnapshot(loaded)
        onQuickCommandsChanged?.(loaded)
      })
      .catch((cause) => setError(normalizeCommandError(cause).message))
  }, [onQuickCommandsChanged])

  useEffect(() => {
    if (activeSessionId) {
      setTargets((current) => (current.size ? current : new Set([activeSessionId])))
    }
  }, [activeSessionId])

  const activeProfile = useMemo(
    () => (activeConnectionId ? assets?.connections.find((c) => c.id === activeConnectionId) : undefined),
    [activeConnectionId, assets?.connections],
  )

  const filtered = useMemo(() => {
    const byGroup = selectedGroupId === 'all'
      ? snapshot.commands
      : snapshot.commands.filter((command) => command.groupId === selectedGroupId)
    const byHost = hostScopeOnly
      ? filterQuickCommandsForHost(byGroup, activeProfile?.id, activeProfile?.groupId)
      : byGroup
    const q = query.trim().toLowerCase()
    if (!q) return byHost
    return byHost.filter((command) =>
      `${command.name} ${command.description ?? ''} ${command.command}`.toLowerCase().includes(q),
    )
  }, [activeProfile?.groupId, activeProfile?.id, hostScopeOnly, query, selectedGroupId, snapshot.commands])

  const selected = snapshot.commands.find((command) => command.id === selectedCommandId)
  const selectedSessions = connected.filter((session) => targets.has(session.id))

  const persist = async (next: QuickCommandSnapshot) => {
    try {
      const saved = await saveQuickCommands(next)
      setSnapshot(saved)
      onQuickCommandsChanged?.(saved)
      setEditing(undefined)
      setError(undefined)
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    }
  }

  const submitGroupForm = async (event: FormEvent) => {
    event.preventDefault()
    const trimmed = groupNameInput.trim()
    if (!trimmed) return
    if (groupFormMode === 'create') {
      const id = crypto.randomUUID()
      await persist({
        ...snapshot,
        groups: [...snapshot.groups, { id, name: trimmed }],
      })
      setSelectedGroupId(id)
    } else if (groupFormMode === 'rename' && selectedGroupId !== 'all') {
      await persist({
        ...snapshot,
        groups: snapshot.groups.map((g) => (g.id === selectedGroupId ? { ...g, name: trimmed } : g)),
      })
    }
    setGroupFormMode(undefined)
    setGroupNameInput('')
  }

  const deleteSelectedGroup = async () => {
    if (selectedGroupId === 'all' || selectedGroupId === 'default') return
    const targetGroup = snapshot.groups.find((g) => g.id === selectedGroupId)
    if (!targetGroup) return
    const ok = await dialog.confirm({
      title: `删除命令分组“${targetGroup.name}”`,
      message: '分组内的快速命令将自动移入“常用命令”分组，不会丢失。',
      confirmLabel: '确认删除',
      danger: true,
    })
    if (!ok) return
    await persist({
      ...snapshot,
      groups: snapshot.groups.filter((g) => g.id !== targetGroup.id),
      commands: snapshot.commands.map((cmd) =>
        cmd.groupId === targetGroup.id ? { ...cmd, groupId: 'default' } : cmd,
      ),
    })
    setSelectedGroupId('all')
  }

  const handleExportCommands = async () => {
    const path = await save({ defaultPath: 'terminalt-quick-commands.json' })
    if (!path) return
    try {
      const summary = await exportQuickCommands(path)
      setNotice(`已导出 ${summary.commands} 条快速命令（${summary.groups} 个分组）`)
      setError(undefined)
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    }
  }

  const handleImportCommands = async () => {
    const chosen = await open({
      multiple: false,
      directory: false,
      filters: [{ name: 'JSON', extensions: ['json'] }],
    })
    const path = Array.isArray(chosen) ? chosen[0] : chosen
    if (!path) return
    try {
      const summary = await importQuickCommands(path, false)
      const reloaded = await loadQuickCommands()
      setSnapshot(reloaded)
      onQuickCommandsChanged?.(reloaded)
      setNotice(`已导入并合并：当前共 ${summary.commands} 条命令（${summary.groups} 个分组）`)
      setError(undefined)
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    }
  }

  const send = async (text: string, execute: boolean) => {
    if (selectedSessions.length === 0) {
      setError('请选择至少一个已连接目标（BROADCAST-NO-TARGETS）')
      return
    }
    const results = await Promise.allSettled(
      selectedSessions.map((session) => writeSession(session.id, text + (execute ? '\r' : ''))),
    )
    const succeeded = results.filter((result) => result.status === 'fulfilled').length
    setNotice(
      `${execute ? '已执行' : '已粘贴'}：${succeeded}/${results.length} 个目标${succeeded < results.length ? '（BROADCAST-PARTIAL-FAILURE）' : ''}`,
    )
  }

  const runSelected = async (execute: boolean) => {
    if (!selected) return
    try {
      await send(renderQuickCommand(selected, values).text, execute)
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    }
  }

  const sshSelectedSessions = selectedSessions.filter((session) => session.backend !== 'localPty')
  const distribute = async () => {
    const chosen = await open({ multiple: true, directory: false })
    const paths = !chosen ? [] : Array.isArray(chosen) ? chosen : [chosen]
    if (!paths.length || !sshSelectedSessions.length) return
    const results = await Promise.allSettled(
      sshSelectedSessions.map((session) =>
        startTransfer(session.id, 'upload', paths, remoteDirectory, 'overwrite'),
      ),
    )
    setNotice(`分发任务：${results.filter((result) => result.status === 'fulfilled').length}/${results.length} 已入队`)
  }

  return (
    <aside className="operations-panel" aria-label="运维工具">
      <header>
        <div>
          <span className="eyebrow">OPERATIONS</span>
          <h2>运维工具</h2>
        </div>
        <button type="button" onClick={onClose} aria-label="关闭运维工具">
          ×
        </button>
      </header>
      <nav>
        <button className={section === 'commands' ? 'active' : ''} onClick={() => setSection('commands')}>
          快速命令
        </button>
        <button className={section === 'broadcast' ? 'active' : ''} onClick={() => setSection('broadcast')}>
          广播与分发
        </button>
        <button className={section === 'batch' ? 'active' : ''} onClick={() => setSection('batch')}>
          批量执行
        </button>
        <button className={section === 'monitor' ? 'active' : ''} onClick={() => setSection('monitor')}>
          服务器监控
        </button>
      </nav>
      {(error || notice) && (
        <div className={error ? 'operations-error' : 'operations-notice'}>{error ?? notice}</div>
      )}
      <TargetPicker sessions={connected} selected={targets} onChange={setTargets} />

      {section === 'commands' && (
        <div className="operations-body">
          <div className="command-group-bar">
            <select
              aria-label="命令分组"
              value={selectedGroupId}
              onChange={(event) => setSelectedGroupId(event.target.value)}
            >
              <option value="all">全部分组 ({snapshot.commands.length})</option>
              {snapshot.groups.map((group) => (
                <option key={group.id} value={group.id}>
                  {group.name}
                </option>
              ))}
            </select>
            <button
              type="button"
              title="新建命令分组"
              onClick={() => {
                setGroupFormMode('create')
                setGroupNameInput('')
              }}
            >
              +分组
            </button>
            {selectedGroupId !== 'all' && (
              <button
                type="button"
                title="重命名当前分组"
                onClick={() => {
                  const found = snapshot.groups.find((g) => g.id === selectedGroupId)
                  setGroupFormMode('rename')
                  setGroupNameInput(found?.name ?? '')
                }}
              >
                改名
              </button>
            )}
            {selectedGroupId !== 'all' && selectedGroupId !== 'default' && (
              <button type="button" className="danger" onClick={() => void deleteSelectedGroup()}>
                删组
              </button>
            )}
            <button
              type="button"
              className={hostScopeOnly ? 'active' : undefined}
              disabled={!activeProfile}
              title={activeProfile ? `仅显示关联到 ${activeProfile.name} 的命令` : '仅在已连接保存主机时可用'}
              onClick={() => setHostScopeOnly((value) => !value)}
            >
              当前主机
            </button>
          </div>

          {groupFormMode && (
            <form className="command-group-form" onSubmit={(e) => void submitGroupForm(e)}>
              <input
                autoFocus
                value={groupNameInput}
                onChange={(event) => setGroupNameInput(event.target.value)}
                placeholder={groupFormMode === 'create' ? '新分组名称' : '修改分组名称'}
              />
              <button type="submit">确定</button>
              <button type="button" onClick={() => setGroupFormMode(undefined)}>
                取消
              </button>
            </form>
          )}

          <div className="command-search">
            <input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="搜索命令"
            />
            <button
              type="button"
              onClick={() => setEditing(newCommand(selectedGroupId === 'all' ? 'default' : selectedGroupId))}
            >
              新建
            </button>
            <button type="button" title="导入快速命令 JSON" onClick={() => void handleImportCommands()}>
              导入
            </button>
            <button type="button" title="导出快速命令 JSON" onClick={() => void handleExportCommands()}>
              导出
            </button>
          </div>

          <div className="command-list">
            {filtered.map((command) => (
              <button
                className={command.id === selectedCommandId ? 'active' : ''}
                key={command.id}
                onClick={() => {
                  setSelectedCommandId(command.id)
                  setValues({})
                }}
              >
                <strong>{command.name}</strong>
                <code>{command.command}</code>
              </button>
            ))}
          </div>

          {selected && (
            <div className="command-preview">
              <strong>参数与预览</strong>
              {selected.parameters.map((parameter) => (
                <label key={parameter.key}>
                  {parameter.label}
                  <input
                    type={parameter.secret ? 'password' : 'text'}
                    value={values[parameter.key] ?? parameter.defaultValue ?? ''}
                    onChange={(event) =>
                      setValues((current) => ({ ...current, [parameter.key]: event.target.value }))
                    }
                  />
                </label>
              ))}
              <pre>{safePreview(selected, values)}</pre>
              <div>
                <button onClick={() => void navigator.clipboard.writeText(safePreview(selected, values))}>
                  复制
                </button>
                <button onClick={() => void runSelected(false)}>粘贴但不执行</button>
                <button className="danger" onClick={() => void runSelected(true)}>
                  立即执行
                </button>
                <button onClick={() => setEditing(selected)}>编辑</button>
              </div>
            </div>
          )}
        </div>
      )}

      {section === 'broadcast' && (
        <div className="operations-body broadcast-body">
          <div className="broadcast-warning">
            <strong>广播模式</strong>
            <span>
              仅发送到上方明确选中的 {selectedSessions.length} 个连接；切换页面不会后台保留输入。
            </span>
          </div>
          <textarea
            value={broadcast}
            onChange={(event) => setBroadcast(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Escape') {
                event.preventDefault()
                setBroadcast('')
              }
            }}
            placeholder="输入要广播的内容"
          />
          <div className="broadcast-actions">
            <button onClick={() => setBroadcast('')}>Escape · 退出</button>
            <button
              onClick={() => {
                void dialog
                  .confirm({
                    title: '确认发送中断信号',
                    message: `向选中的 ${selectedSessions.length} 个目标同时发送 Ctrl+C？`,
                    confirmLabel: '发送 Ctrl+C',
                    danger: true,
                  })
                  .then((ok) => {
                    if (ok) void send('\u0003', false)
                  })
              }}
            >
              发送 Ctrl+C
            </button>
            <button onClick={() => void send(broadcast, false)}>粘贴</button>
            <button className="danger" onClick={() => void send(broadcast, true)}>
              发送并执行
            </button>
          </div>
          <div className="distribution">
            <strong>批量文件分发</strong>
            <label>
              远端目录
              <input
                value={remoteDirectory}
                onChange={(event) => setRemoteDirectory(event.target.value)}
              />
            </label>
            {selectedSessions.length > sshSelectedSessions.length && (
              <small className="operations-boundary-note">
                已自动跳过本地终端会话（仅支持向 {sshSelectedSessions.length} 个 SSH 会话分发文件）
              </small>
            )}
            <button disabled={!sshSelectedSessions.length} onClick={() => void distribute()}>
              选择文件并分发
            </button>
          </div>
        </div>
      )}

      {section === 'batch' && (
        <BatchExecView selectedSessions={selectedSessions} quickCommands={snapshot.commands} />
      )}

      {section === 'monitor' && <MonitorView sessions={selectedSessions} />}

      {editing && (
        <CommandEditor
          command={editing}
          groups={snapshot.groups}
          assets={assets}
          onCancel={() => setEditing(undefined)}
          onSave={(command) =>
            void persist({
              ...snapshot,
              commands: [...snapshot.commands.filter((item) => item.id !== command.id), command],
            })
          }
          onDelete={() =>
            void persist({
              ...snapshot,
              commands: snapshot.commands.filter((item) => item.id !== editing.id),
            })
          }
        />
      )}
    </aside>
  )
}

function TargetPicker({
  sessions,
  selected,
  onChange,
}: {
  sessions: ManagedSession[]
  selected: Set<string>
  onChange: (value: Set<string>) => void
}) {
  return (
    <div className="target-picker">
      <span>
        目标 {selected.size}/{sessions.length}
      </span>
      {sessions.map((session) => (
        <label key={session.id}>
          <input
            type="checkbox"
            checked={selected.has(session.id)}
            onChange={() => {
              const next = new Set(selected)
              if (next.has(session.id)) next.delete(session.id)
              else next.add(session.id)
              onChange(next)
            }}
          />
          {session.title}
          {session.backend === 'localPty' && <em className="backend-chip">本地</em>}
        </label>
      ))}
    </div>
  )
}

function CommandEditor({
  command,
  groups,
  assets,
  onCancel,
  onSave,
  onDelete,
}: {
  command: QuickCommand
  groups: QuickCommandGroup[]
  assets?: ConnectionAssetSnapshot
  onCancel: () => void
  onSave: (value: QuickCommand) => void
  onDelete: () => void
}) {
  const [draft, setDraft] = useState(command)
  const parameters = useMemo(() => {
    try {
      return parseParameters(draft.command, draft.parameters)
    } catch {
      return draft.parameters
    }
  }, [draft.command, draft.parameters])

  const submit = (event: FormEvent) => {
    event.preventDefault()
    try {
      onSave({
        ...draft,
        parameters: parseParameters(draft.command, parameters),
        updatedAt: new Date().toISOString(),
      })
    } catch {
      return
    }
  }

  const toggleScope = (kind: 'connectionIds' | 'connectionGroupIds', id: string) => {
    const current = new Set(draft[kind] ?? [])
    if (current.has(id)) current.delete(id)
    else current.add(id)
    setDraft({ ...draft, [kind]: [...current] })
  }

  return (
    <div className="operations-dialog-backdrop">
      <form className="operations-dialog" onSubmit={submit}>
        <span className="eyebrow">QUICK COMMAND</span>
        <h2>快速命令</h2>
        <label>
          名称
          <input
            autoFocus
            value={draft.name}
            onChange={(event) => setDraft({ ...draft, name: event.target.value })}
          />
        </label>
        <label>
          所属分组
          <select
            value={draft.groupId}
            onChange={(event) => setDraft({ ...draft, groupId: event.target.value })}
          >
            {groups.map((group) => (
              <option key={group.id} value={group.id}>
                {group.name}
              </option>
            ))}
          </select>
        </label>
        <label>
          命令模板
          <textarea
            value={draft.command}
            onChange={(event) => setDraft({ ...draft, command: event.target.value })}
            placeholder="systemctl status ${service}"
          />
        </label>
        {parameters.map((parameter) => (
          <div className="parameter-row" key={parameter.key}>
            <span>{parameter.key}</span>
            <label>
              <input
                type="checkbox"
                checked={parameter.secret}
                onChange={(event) =>
                  setDraft({
                    ...draft,
                    parameters: parameters.map((item) =>
                      item.key === parameter.key
                        ? {
                            ...item,
                            secret: event.target.checked,
                            defaultValue: event.target.checked ? undefined : item.defaultValue,
                          }
                        : item,
                    ),
                  })
                }
              />
              秘密
            </label>
          </div>
        ))}
        {assets && (assets.groups.length > 0 || assets.connections.length > 0) && (
          <div className="command-scope-editor">
            <small>关联作用域（留空表示全局适用）</small>
            <div className="command-scope-chips">
              {assets.groups.slice(0, 8).map((group) => (
                <label key={group.id}>
                  <input
                    type="checkbox"
                    checked={(draft.connectionGroupIds ?? []).includes(group.id)}
                    onChange={() => toggleScope('connectionGroupIds', group.id)}
                  />
                  组:{group.name}
                </label>
              ))}
              {assets.connections.slice(0, 10).map((conn) => (
                <label key={conn.id}>
                  <input
                    type="checkbox"
                    checked={(draft.connectionIds ?? []).includes(conn.id)}
                    onChange={() => toggleScope('connectionIds', conn.id)}
                  />
                  {conn.name}
                </label>
              ))}
            </div>
          </div>
        )}
        <div>
          <button type="button" className="danger" onClick={onDelete}>
            删除
          </button>
          <button type="button" onClick={onCancel}>
            取消
          </button>
          <button type="submit">保存</button>
        </div>
      </form>
    </div>
  )
}

function safePreview(command: QuickCommand, values: Record<string, string>): string {
  try {
    const result = renderQuickCommand(command, values)
    return result.secretValues.reduce((text, secret) => text.replaceAll(secret, '••••••'), result.text)
  } catch (cause) {
    return cause instanceof Error ? cause.message : String(cause)
  }
}

function newCommand(groupId = 'default'): QuickCommand {
  return {
    id: crypto.randomUUID(),
    groupId,
    name: '',
    command: '',
    parameters: [],
    connectionIds: [],
    connectionGroupIds: [],
    updatedAt: new Date().toISOString(),
  }
}
