import { useEffect, useRef } from 'react'
import type { TerminalSettings } from '../../domain/terminal/settings'
import { UpdateSession } from '../../domain/update/updateService'

interface UpdateStartupCheckProps {
  currentVersion: string
  settings: TerminalSettings
  onChange: (settings: TerminalSettings) => void
}

export function UpdateStartupCheck({ currentVersion, settings, onChange }: UpdateStartupCheckProps) {
  const started = useRef(false)
  const settingsRef = useRef(settings)
  const onChangeRef = useRef(onChange)
  settingsRef.current = settings
  onChangeRef.current = onChange
  useEffect(() => {
    if (!settings.checkUpdatesOnStartup || started.current || !/^\d/.test(currentVersion)) return
    started.current = true
    const session = new UpdateSession()
    const timer = window.setTimeout(() => {
      void session.check()
        .then((candidate) => onChangeRef.current({
          ...settingsRef.current,
          lastUpdateCheckAt: new Date().toISOString(),
          lastUpdateCheckResult: candidate ? `发现 ${candidate.version}` : '已是最新版本',
        }))
        .catch(() => onChangeRef.current({
          ...settingsRef.current,
          lastUpdateCheckAt: new Date().toISOString(),
          lastUpdateCheckResult: '启动检查失败（非阻断）',
        }))
    }, 1_200)
    return () => { window.clearTimeout(timer); void session.close() }
  }, [currentVersion, settings.checkUpdatesOnStartup])
  return null
}
