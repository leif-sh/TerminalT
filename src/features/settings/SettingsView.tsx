import { useCallback, useEffect, useState, type ReactNode } from 'react'
import { open, save } from '@tauri-apps/plugin-dialog'
import { Icon } from '../../components/Icon'
import { useDialog } from '../../components/dialogContext'
import type { ConnectionAssetSnapshot } from '../../domain/connection/types'
import type { DetectedLocalShell, LocalProfileSnapshot } from '../../domain/local/types'
import { validateHighlightRule } from '../../domain/terminal/highlights'
import {
  normalizeCustomTheme,
  normalizeTerminalSettings,
  resolveTerminalTheme,
  terminalThemeOptions,
  type CustomTerminalTheme,
  type TerminalHighlightRule,
  type TerminalSettings,
} from '../../domain/terminal/settings'
import {
  defaultShortcutBindings,
  formatKeyboardEventToShortcut,
  getShortcutActionMeta,
  normalizeShortcut,
  RESERVED_SHELL_SHORTCUTS,
  validateShortcutBindings,
  type ShortcutAction,
  type ShortcutBindings,
} from '../../domain/terminal/shortcuts'
import { setLocale, t, useI18n, type AppLocale } from '../../lib/i18n'
import {
  clearDiagnostics,
  clearHostKeys,
  clearRecentTargets,
  deleteHostKey,
  diagnosticsPath,
  exportConnectionAssets,
  exportDiagnostics,
  importConnectionAssets,
  listHostKeys,
} from '../../lib/ipc'
import { LocalProfilesSettings } from '../local/LocalProfilesSettings'
import { UpdateSettings } from '../updates/UpdateSettings'

export type SettingsSection = 'general' | 'terminal' | 'local' | 'shortcuts' | 'security' | 'updates' | 'logs'

interface SettingsViewProps {
  currentVersion: string
  settings: TerminalSettings
  assets?: ConnectionAssetSnapshot
  detectedLocalShells: DetectedLocalShell[]
  localProfiles: LocalProfileSnapshot
  error?: string
  requestedSection?: SettingsSection
  onSectionHandled?: () => void
  onChange: (settings: TerminalSettings) => void
  onAssetsChanged: () => Promise<void>
  onRefreshLocalShells: () => Promise<void>
  onLocalProfilesChanged: (snapshot: LocalProfileSnapshot) => void
  onOpenLocalSession: (profileId?: string, title?: string) => void
  onOpenIdentities: () => void
  onOpenSshKeys: () => void
  onOpenSshConfigImport: () => void
}

export function SettingsView({
  currentVersion,
  settings,
  assets,
  detectedLocalShells,
  localProfiles,
  error,
  requestedSection,
  onSectionHandled,
  onChange,
  onAssetsChanged,
  onRefreshLocalShells,
  onLocalProfilesChanged,
  onOpenLocalSession,
  onOpenIdentities,
  onOpenSshKeys,
  onOpenSshConfigImport,
}: SettingsViewProps) {
  const { locale } = useI18n()
  const dialog = useDialog()
  const [section, setSection] = useState<SettingsSection>('terminal')
  const [hostKeys, setHostKeys] = useState<Awaited<ReturnType<typeof listHostKeys>>>([])
  const [message, setMessage] = useState<string>()
  const [logPath, setLogPath] = useState('')
  const [recordingAction, setRecordingAction] = useState<ShortcutAction>()
  const [shortcutError, setShortcutError] = useState<string>()
  const [globalHotkeyDraft, setGlobalHotkeyDraft] = useState(settings.globalHotkey)
  const [globalHotkeyError, setGlobalHotkeyError] = useState<string>()
  useEffect(() => {
    setGlobalHotkeyDraft(settings.globalHotkey)
  }, [settings.globalHotkey])
  const [ruleName, setRuleName] = useState('')
  const [rulePattern, setRulePattern] = useState('')
  const [ruleIsRegex, setRuleIsRegex] = useState(true)
  const [ruleCaseSensitive, setRuleCaseSensitive] = useState(false)
  const [ruleUseFg, setRuleUseFg] = useState(true)
  const [ruleFg, setRuleFg] = useState('#fb7185')
  const [ruleUseBg, setRuleUseBg] = useState(false)
  const [ruleBg, setRuleBg] = useState('#3b1824')
  const [ruleError, setRuleError] = useState<string>()
  const update = <Key extends keyof TerminalSettings>(key: Key, value: TerminalSettings[Key]) => {
    onChange(normalizeTerminalSettings({ ...settings, [key]: value }))
  }
  const updateCustomTheme = (key: keyof CustomTerminalTheme, value: string | undefined) => {
    const next = { ...(settings.customTheme ?? {}), [key]: value || undefined }
    update('customTheme', normalizeCustomTheme(next))
  }
  const applyShortcuts = useCallback((nextShortcuts: ShortcutBindings) => {
    const validation = validateShortcutBindings(nextShortcuts)
    if (validation) {
      setShortcutError(`${validation.message} (${validation.code})`)
      return
    }
    setShortcutError(undefined)
    onChange(normalizeTerminalSettings({ ...settings, shortcuts: nextShortcuts }))
  }, [onChange, settings])

  useEffect(() => {
    if (requestedSection) {
      setSection(requestedSection)
      onSectionHandled?.()
    }
  }, [onSectionHandled, requestedSection])

  useEffect(() => { if (section === 'security') void listHostKeys().then(setHostKeys); if (section === 'logs') void diagnosticsPath().then(setLogPath) }, [section])

  useEffect(() => {
    if (!recordingAction) return
    const handleRecord = (event: KeyboardEvent) => {
      event.preventDefault()
      event.stopPropagation()
      if (event.key === 'Escape') {
        setRecordingAction(undefined)
        return
      }
      const formatted = formatKeyboardEventToShortcut(event)
      if (!formatted) {
        setShortcutError('请按下包含 Ctrl 或 Alt 的有效组合键 (SHORTCUT-INVALID)')
        return
      }
      const next = { ...settings.shortcuts, [recordingAction]: formatted }
      setRecordingAction(undefined)
      applyShortcuts(next)
    }
    window.addEventListener('keydown', handleRecord, true)
    return () => window.removeEventListener('keydown', handleRecord, true)
  }, [applyShortcuts, recordingAction, settings.shortcuts])

  const previewTheme = resolveTerminalTheme(settings)
  const exportAssets = async () => { const path = await save({ defaultPath: 'terminalt-connections.json', filters: [{ name: 'JSON', extensions: ['json'] }] }); if (!path) return; const result = await exportConnectionAssets(path); setMessage(`已导出 ${result.connections} 个连接、${result.groups} 个分组到 ${result.path}`) }
  const importAssets = async () => { const path = await open({ multiple: false, filters: [{ name: 'JSON', extensions: ['json'] }] }); if (!path) return; const result = await importConnectionAssets(path); await onAssetsChanged(); setMessage(`已导入 ${result.connections} 个连接；重名 ${result.duplicateNames}，重建 ID ${result.regeneratedIds}`) }
  return (
    <section className="settings-layout">
      <aside className="settings-sidebar">
        <header className="panel-header">
          <div><span className="eyebrow">PREFERENCES</span><h1>{t('settings')}</h1></div>
        </header>
        <div className="settings-nav-group">
          <div className="settings-nav-group-label">{t('settingsGroupPreferences')}</div>
          <button className={section === 'general' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('general')}><Icon name="settings" />{t('generalSettings')}</button>
          <button className={section === 'terminal' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('terminal')}><Icon name="terminal" />{t('terminalSettings')}</button>
          <button className={section === 'local' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('local')}><Icon name="sliders" />{t('localSettings')}</button>
          <button className={section === 'shortcuts' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('shortcuts')}><Icon name="command" />{t('shortcutsSettings')}</button>
        </div>
        <div className="settings-nav-group">
          <div className="settings-nav-group-label">{t('settingsGroupSecurity')}</div>
          <button className={section === 'security' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('security')}><Icon name="shield" />{t('securitySettings')}</button>
        </div>
        <div className="settings-nav-group">
          <div className="settings-nav-group-label">{t('settingsGroupSystem')}</div>
          <button className={section === 'updates' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('updates')}><Icon name="download" />{t('updatesSettings')}</button>
          <button className={section === 'logs' ? 'settings-nav active' : 'settings-nav'} type="button" onClick={() => setSection('logs')}><Icon name="log" />{t('logsSettings')}</button>
        </div>
      </aside>
      <div className="settings-content">
        {error && <div className="settings-error" role="alert">{error}</div>}
        {message && <div className="settings-message">{message}</div>}
        {section === 'terminal' && <>
        <header>
          <span className="eyebrow">TERMINAL</span>
          <h2>终端显示与会话</h2>
          <p>修改会立即应用到所有已打开终端，并同步更新远端 PTY 尺寸。</p>
        </header>
        <div className="settings-card">
          <SettingControl label="字体族" hint="优先使用已安装的等宽字体"><input value={settings.fontFamily} onChange={(event) => update('fontFamily', event.target.value)} /></SettingControl>
          <SettingControl label="字号" hint="10～32 px（支持单窗格 Ctrl+滚轮 缩放）"><input type="number" min="10" max="32" value={settings.fontSize} onChange={(event) => update('fontSize', Number(event.target.value))} /></SettingControl>
          <SettingControl label="行高" hint="1.0～2.0"><input type="number" min="1" max="2" step="0.1" value={settings.lineHeight} onChange={(event) => update('lineHeight', Number(event.target.value))} /></SettingControl>
          <SettingControl label="终端主题" hint="内置 6 套终端配色，可下方微调调色板"><select value={settings.theme} onChange={(event) => update('theme', event.target.value as TerminalSettings['theme'])}>{terminalThemeOptions.map((item) => <option key={item.id} value={item.id}>{item.label}</option>)}</select></SettingControl>
          <SettingControl label="自定义调色板" hint="覆盖当前主题的背景、前景、光标或选区色">
            <div className="custom-theme-controls">
              <label title="背景色"><span>背景</span><input type="color" value={previewTheme.background ?? '#050b15'} onChange={(event) => updateCustomTheme('background', event.target.value)} /></label>
              <label title="前景色"><span>前景</span><input type="color" value={previewTheme.foreground ?? '#d9e5f5'} onChange={(event) => updateCustomTheme('foreground', event.target.value)} /></label>
              <label title="光标色"><span>光标</span><input type="color" value={previewTheme.cursor ?? '#5f8cff'} onChange={(event) => updateCustomTheme('cursor', event.target.value)} /></label>
              <button type="button" disabled={!settings.customTheme} onClick={() => update('customTheme', undefined)}>重置</button>
            </div>
          </SettingControl>
          <SettingControl label="光标形状" hint="块、竖线或下划线"><select value={settings.cursorStyle} onChange={(event) => update('cursorStyle', event.target.value as TerminalSettings['cursorStyle'])}><option value="block">块</option><option value="bar">竖线</option><option value="underline">下划线</option></select></SettingControl>
          <SettingControl label="光标闪烁" hint="应用到全部会话"><input type="checkbox" checked={settings.cursorBlink} onChange={(event) => update('cursorBlink', event.target.checked)} /></SettingControl>
          <SettingControl label="滚动缓冲" hint="1,000～100,000 行"><input type="number" min="1000" max="100000" step="1000" value={settings.scrollback} onChange={(event) => update('scrollback', Number(event.target.value))} /></SettingControl>
          <SettingControl label="选中自动复制" hint="鼠标选区完成时自动写入剪贴板"><input type="checkbox" checked={settings.copyOnSelect} onChange={(event) => update('copyOnSelect', event.target.checked)} /></SettingControl>
          <SettingControl label="鼠标右键行为" hint="直接粘贴仍受多行/超长安全粘贴保护"><select value={settings.rightClickAction} onChange={(event) => update('rightClickAction', event.target.value as TerminalSettings['rightClickAction'])}><option value="menu">打开上下文菜单</option><option value="paste">直接粘贴剪贴板</option></select></SettingControl>
          <SettingControl label="中键点击粘贴" hint="按下鼠标滚轮中键粘贴到当前终端"><input type="checkbox" checked={settings.middleClickPaste} onChange={(event) => update('middleClickPaste', event.target.checked)} /></SettingControl>
          <SettingControl label="Bell 响铃提醒" hint="收到终端 Bell 字符时触发工作区提醒"><input type="checkbox" checked={settings.bellNotificationEnabled} onChange={(event) => update('bellNotificationEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label="长任务完成提醒" hint="长耗时指令静默完成后提示并标记后台标签"><input type="checkbox" checked={settings.longTaskNotificationEnabled} onChange={(event) => update('longTaskNotificationEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label="长任务提醒阈值（秒）" hint="3～3600 秒"><input type="number" min="3" max="3600" disabled={!settings.longTaskNotificationEnabled} value={settings.longTaskThresholdSeconds} onChange={(event) => update('longTaskThresholdSeconds', Number(event.target.value))} /></SettingControl>
        </div>
        <div className="settings-card highlight-rules-card">
          <div className="highlight-rules-header">
            <div>
              <strong>终端关键字高亮规则</strong>
              <span>按正则或文本实时着重标记日志关键字（仅作用于普通终端缓冲）</span>
            </div>
          </div>
          {ruleError && <div className="settings-error" role="alert">{ruleError}</div>}
          <div className="highlight-rule-form">
            <input value={ruleName} onChange={(e) => setRuleName(e.target.value)} placeholder="规则名称（如 ERROR）" />
            <input value={rulePattern} onChange={(e) => setRulePattern(e.target.value)} placeholder="匹配文本或正则（如 ERROR|FATAL）" />
            <label><input type="checkbox" checked={ruleIsRegex} onChange={(e) => setRuleIsRegex(e.target.checked)} />正则</label>
            <label><input type="checkbox" checked={ruleCaseSensitive} onChange={(e) => setRuleCaseSensitive(e.target.checked)} />区分大小写</label>
            <label><input type="checkbox" checked={ruleUseFg} onChange={(e) => setRuleUseFg(e.target.checked)} />前景<input type="color" disabled={!ruleUseFg} value={ruleFg} onChange={(e) => setRuleFg(e.target.value)} /></label>
            <label><input type="checkbox" checked={ruleUseBg} onChange={(e) => setRuleUseBg(e.target.checked)} />背景<input type="color" disabled={!ruleUseBg} value={ruleBg} onChange={(e) => setRuleBg(e.target.value)} /></label>
            <button
              type="button"
              onClick={() => {
                const candidate: TerminalHighlightRule = {
                  id: crypto.randomUUID(),
                  name: ruleName.trim(),
                  pattern: rulePattern,
                  isRegex: ruleIsRegex,
                  caseSensitive: ruleCaseSensitive,
                  foreground: ruleUseFg ? ruleFg : undefined,
                  background: ruleUseBg ? ruleBg : undefined,
                  enabled: true,
                }
                const err = validateHighlightRule(candidate)
                if (err) {
                  setRuleError(err)
                  return
                }
                setRuleError(undefined)
                update('highlightRules', [...settings.highlightRules, candidate])
                setRuleName('')
                setRulePattern('')
              }}
            >
              添加规则
            </button>
          </div>
          {settings.highlightRules.length > 0 && (
            <div className="highlight-rule-list">
              {settings.highlightRules.map((rule) => (
                <div className="highlight-rule-item" key={rule.id}>
                  <input
                    type="checkbox"
                    checked={rule.enabled}
                    aria-label={`启用高亮规则 ${rule.name}`}
                    onChange={(e) =>
                      update(
                        'highlightRules',
                        settings.highlightRules.map((r) => (r.id === rule.id ? { ...r, enabled: e.target.checked } : r)),
                      )
                    }
                  />
                  <strong>{rule.name}</strong>
                  <code style={{ color: rule.foreground, backgroundColor: rule.background }}>{rule.pattern}</code>
                  <small>{rule.isRegex ? '正则' : '文本'}{rule.caseSensitive ? ' · 大小写敏感' : ''}</small>
                  <button
                    type="button"
                    className="danger"
                    onClick={() =>
                      update(
                        'highlightRules',
                        settings.highlightRules.filter((r) => r.id !== rule.id),
                      )
                    }
                  >
                    删除
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
        <div className={`terminal-settings-preview terminal-theme-${settings.theme}`} style={{ fontFamily: settings.fontFamily, fontSize: settings.fontSize, lineHeight: settings.lineHeight, backgroundColor: previewTheme.background, color: previewTheme.foreground }}><span>terminalt@preview</span> $ echo "设置预览"<br /><strong>设置预览</strong><i className={`preview-cursor ${settings.cursorBlink ? 'blink' : ''}`} style={{ backgroundColor: previewTheme.cursor }} /></div>
        <div className="architecture-note">
          <Icon name="server" />
          <div>
            <strong>设置已自动保存</strong>
            <span>终端设置保存在本机，不包含服务器或凭据信息。</span>
          </div>
        </div>
        </>}
        {section === 'local' && (
          <LocalProfilesSettings
            detectedShells={detectedLocalShells}
            snapshot={localProfiles}
            onRefreshShells={onRefreshLocalShells}
            onSnapshotChanged={onLocalProfilesChanged}
            onOpenLocalSession={onOpenLocalSession}
          />
        )}
        {section === 'shortcuts' && <>
        <header>
          <span className="eyebrow">KEYBINDINGS</span>
          <h2>快捷键与冲突保护</h2>
          <p>禁止覆盖 Ctrl+C / Ctrl+W / Ctrl+R 等常用 Shell 控制键，防止工作区误拦截终端输入。</p>
        </header>
        {shortcutError && <div className="settings-error" role="alert">{shortcutError}</div>}
        <div className="settings-card">
          <SettingControl label="终端按键优先" hint="焦点位于终端内时，将非 Shift/Alt 控制键优先发送给远端 Shell">
            <input type="checkbox" checked={settings.terminalPriorityShortcuts} onChange={(event) => update('terminalPriorityShortcuts', event.target.checked)} />
          </SettingControl>
          {getShortcutActionMeta(locale).map((meta) => {
            const recording = recordingAction === meta.action
            return (
              <div className="setting-row" key={meta.action}>
                <span className="setting-icon"><Icon name="key" /></span>
                <div><strong>{meta.label}</strong><span>{meta.hint}</span></div>
                <div className="shortcut-recorder">
                  <kbd>{settings.shortcuts[meta.action]}</kbd>
                  <button
                    type="button"
                    className={recording ? 'recording' : undefined}
                    onClick={() => { setShortcutError(undefined); setRecordingAction(recording ? undefined : meta.action) }}
                  >
                    {recording ? (locale === 'en-US' ? 'Press key... (Esc)' : '请按键… (Esc 取消)') : (locale === 'en-US' ? 'Edit' : '修改')}
                  </button>
                </div>
              </div>
            )
          })}
        </div>
        <div className="settings-actions-card shortcut-reset-row">
          <button type="button" onClick={() => { setRecordingAction(undefined); applyShortcuts({ ...defaultShortcutBindings }) }}>恢复默认快捷键</button>
        </div>
        </>}
        {section === 'general' && <><header><span className="eyebrow">GENERAL</span><h2>{t('generalSettings')}</h2><p>{t('desktopIntegrationDesc')}</p></header><div className="settings-card">
          <SettingControl label={t('language')} hint={t('languageHint')}>
            <select
              aria-label={t('language')}
              value={settings.language}
              onChange={(event) => {
                const nextLocale = event.target.value as AppLocale
                setLocale(nextLocale)
                update('language', nextLocale)
              }}
            >
              <option value="zh-CN">{t('simplifiedChinese')}</option>
              <option value="en-US">{t('englishUS')}</option>
            </select>
          </SettingControl>
          <SettingControl label={t('minimizeToTray')} hint={t('minimizeToTrayHint')}><input type="checkbox" checked={settings.minimizeToTray} onChange={(event) => update('minimizeToTray', event.target.checked)} /></SettingControl>
          <SettingControl label={t('globalHotkeyEnabled')} hint={t('globalHotkeyEnabledHint')}><input type="checkbox" checked={settings.globalHotkeyEnabled} onChange={(event) => update('globalHotkeyEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label={t('globalHotkeyLabel')} hint={t('globalHotkeyHint')}>
            <div className="path-setting">
              <input
                type="text"
                disabled={!settings.globalHotkeyEnabled}
                value={globalHotkeyDraft}
                onChange={(event) => setGlobalHotkeyDraft(event.target.value)}
                onBlur={() => {
                  const normalized = normalizeShortcut(globalHotkeyDraft)
                  if (!normalized || RESERVED_SHELL_SHORTCUTS.has(normalized)) {
                    setGlobalHotkeyError(t('shortcutInvalid'))
                    setGlobalHotkeyDraft(settings.globalHotkey)
                    return
                  }
                  setGlobalHotkeyError(undefined)
                  setGlobalHotkeyDraft(normalized)
                  update('globalHotkey', normalized)
                }}
              />
            </div>
            {globalHotkeyError && <span className="inline-error">{globalHotkeyError}</span>}
          </SettingControl>
          <SettingControl label={t('quakeModeEnabled')} hint={t('quakeModeEnabledHint')}><input type="checkbox" checked={settings.quakeModeEnabled} onChange={(event) => update('quakeModeEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label="关闭会话确认" hint="连接中的标签关闭前提示"><input type="checkbox" checked={settings.confirmCloseSession} onChange={(event) => update('confirmCloseSession', event.target.checked)} /></SettingControl>
          <SettingControl label="连接超时" hint="5～60 秒，新会话生效"><input type="number" min="5" max="60" value={settings.connectionTimeoutSeconds} onChange={(event) => update('connectionTimeoutSeconds', Number(event.target.value))} /></SettingControl>
          <SettingControl label="SSH Keepalive" hint="新会话和手动重连时生效"><input type="checkbox" checked={settings.keepaliveEnabled} onChange={(event) => update('keepaliveEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label="Keepalive 间隔" hint="5～300 秒"><input type="number" min="5" max="300" disabled={!settings.keepaliveEnabled} value={settings.keepaliveSeconds} onChange={(event) => update('keepaliveSeconds', Number(event.target.value))} /></SettingControl>
          <SettingControl label="自动重连" hint="仅对已保存连接的可重试意外断线生效，默认关闭"><input type="checkbox" checked={settings.autoReconnectEnabled} onChange={(event) => update('autoReconnectEnabled', event.target.checked)} /></SettingControl>
          <SettingControl label="最大重连次数" hint="1～10 次，达到上限后转为手动处理"><input type="number" min="1" max="10" disabled={!settings.autoReconnectEnabled} value={settings.autoReconnectMaxAttempts} onChange={(event) => update('autoReconnectMaxAttempts', Number(event.target.value))} /></SettingControl>
          <SettingControl label="重连基础退避" hint="1～30 秒，按 1×、2×、4× 指数增长"><input type="number" min="1" max="30" disabled={!settings.autoReconnectEnabled} value={settings.autoReconnectBaseDelaySeconds} onChange={(event) => update('autoReconnectBaseDelaySeconds', Number(event.target.value))} /></SettingControl>
          <SettingControl label="默认下载目录" hint="目录必须存在并可写"><div className="path-setting"><input readOnly value={settings.defaultDownloadDirectory} /><button type="button" onClick={async () => { const path = await open({ directory: true, multiple: false, defaultPath: settings.defaultDownloadDirectory }); if (path) update('defaultDownloadDirectory', path) }}>选择</button></div></SettingControl>
          <SettingControl label="SFTP 最大并发传输数" hint="1～8 个跨会话并发传输任务"><input type="number" min="1" max="8" value={settings.transferMaxConcurrency} onChange={(event) => update('transferMaxConcurrency', Number(event.target.value))} /></SettingControl>
          <SettingControl label="默认单任务限速 (KB/s)" hint="0 表示不限速；传输中可按任务单独调整"><input type="number" min="0" max="1000000" step="128" value={settings.transferBandwidthLimitKbps} onChange={(event) => update('transferBandwidthLimitKbps', Number(event.target.value))} /></SettingControl>
          <SettingControl label="外部编辑器命令" hint="留空使用系统默认程序；如 code 或完整 .exe 路径"><input type="text" maxLength={512} placeholder="留空使用系统默认编辑器" value={settings.externalEditorCommand} onChange={(event) => update('externalEditorCommand', event.target.value)} /></SettingControl>
        </div></>}
        {section === 'security' && <><header><span className="eyebrow">SECURITY & DATA</span><h2>历史、主机指纹与数据迁移</h2><p>导出不包含密码、口令、私钥内容或凭据引用。</p></header><div className="settings-card settings-actions-card">
          <button type="button" onClick={() => void exportAssets()}>导出连接配置</button><button type="button" onClick={() => void importAssets()}>导入连接配置</button>
          <button type="button" onClick={onOpenSshConfigImport}>导入 ~/.ssh/config</button>
          <button type="button" onClick={onOpenIdentities}>管理凭据模板（{assets?.identities?.length ?? 0}）</button>
          <button type="button" onClick={onOpenSshKeys}>SSH 密钥生成与公钥部署</button>
          <button type="button" onClick={() => { void dialog.confirm({ title: '清除快速连接历史', message: '将清空最近快速连接记录，不影响已保存连接。', confirmLabel: '确认清除', danger: true }).then((ok) => { if (ok) void clearRecentTargets().then(onAssetsChanged) }) }}>清除最近历史（{assets?.recentTargets.length ?? 0}）</button>
          <button className="danger" type="button" onClick={() => { void dialog.confirm({ title: '清除全部主机指纹', message: '清除后下次连接所有服务器都需要重新核对并确认主机密钥指纹。', confirmLabel: '确认清除', danger: true }).then((ok) => { if (ok) void clearHostKeys().then(() => setHostKeys([])) }) }}>清除全部指纹</button>
        </div><div className="settings-records">{hostKeys.map((record) => <div key={`${record.host}:${record.port}`}><strong>{record.host}:{record.port}</strong><span>{record.algorithm} · {record.fingerprintSha256} · {new Date(record.trustedAt).toLocaleString()}</span><button type="button" onClick={() => void deleteHostKey(record.host, record.port).then(() => listHostKeys().then(setHostKeys))}>删除</button></div>)}</div></>}
        {section === 'updates' && <UpdateSettings currentVersion={currentVersion} settings={settings} onChange={onChange} />}
        {section === 'logs' && <><header><span className="eyebrow">DIAGNOSTICS</span><h2>诊断日志</h2><p>保留 7 天、最多 10 MB；不记录终端正文、密码或私钥内容。</p></header><div className="settings-card settings-actions-card"><span className="log-path">{logPath}</span><button type="button" onClick={() => void navigator.clipboard.writeText(logPath)}>复制日志位置</button><button type="button" onClick={async () => { const path = await save({ defaultPath: 'terminalt-diagnostics.log' }); if (path) setMessage(`已导出 ${(await exportDiagnostics(path)).files} 个日志文件`) }}>导出脱敏日志</button><button className="danger" type="button" onClick={() => { void dialog.confirm({ title: '清除诊断日志', message: '将删除全部本地脱敏诊断日志文件。', confirmLabel: '确认清除', danger: true }).then((ok) => { if (ok) void clearDiagnostics().then(() => setMessage('诊断日志已清除')) }) }}>清除日志</button></div></>}
      </div>
    </section>
  )
}

function SettingControl({ label, hint, children }: { label: string; hint: string; children: ReactNode }) {
  return (
    <div className="setting-row">
      <span className="setting-icon"><Icon name="terminal" /></span>
      <div><strong>{label}</strong><span>{hint}</span></div>
      <div className="setting-control">{children}</div>
    </div>
  )
}
