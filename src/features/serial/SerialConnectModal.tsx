import { useEffect, useState } from 'react'
import { Icon } from '../../components/Icon'
import {
  SERIAL_BAUD_PRESETS,
  validateSerialInput,
  type SerialDataBits,
  type SerialFlowControl,
  type SerialParity,
  type SerialPortInfo,
  type SerialProfile,
  type SerialProfileSnapshot,
  type SerialStopBits,
  type StartSerialSessionRequest,
} from '../../domain/serial/types'
import { useI18n } from '../../lib/i18n'
import {
  deleteSerialProfile,
  listSerialPorts,
  listSerialProfiles,
  normalizeCommandError,
  saveSerialProfile,
} from '../../lib/ipc'

interface SerialConnectModalProps {
  open: boolean
  onClose: () => void
  onConnect: (request: StartSerialSessionRequest) => Promise<void>
}

export function SerialConnectModal({ open, onClose, onConnect }: SerialConnectModalProps) {
  const { locale, t } = useI18n()
  const [ports, setPorts] = useState<SerialPortInfo[]>([])
  const [profiles, setProfiles] = useState<SerialProfileSnapshot>({ schemaVersion: 1, profiles: [] })
  const [selectedProfileId, setSelectedProfileId] = useState<string>('')
  const [profileName, setProfileName] = useState('')
  const [portName, setPortName] = useState('')
  const [baudRate, setBaudRate] = useState(115200)
  const [dataBits, setDataBits] = useState<SerialDataBits>('eight')
  const [stopBits, setStopBits] = useState<SerialStopBits>('one')
  const [parity, setParity] = useState<SerialParity>('none')
  const [flowControl, setFlowControl] = useState<SerialFlowControl>('none')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string>()
  const [notice, setNotice] = useState<string>()

  const loadData = async () => {
    try {
      const [detectedPorts, savedProfiles] = await Promise.all([listSerialPorts(), listSerialProfiles()])
      setPorts(detectedPorts)
      setProfiles(savedProfiles)
      setPortName((current) => current || detectedPorts[0]?.portName || 'COM3')
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    }
  }

  useEffect(() => {
    if (!open) {
      setError(undefined)
      setNotice(undefined)
      return
    }
    void loadData()
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !busy) onClose()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [busy, onClose, open])

  if (!open) return null

  const applyProfile = (profile: SerialProfile) => {
    setSelectedProfileId(profile.id)
    setProfileName(profile.name)
    setPortName(profile.portName)
    setBaudRate(profile.baudRate)
    setDataBits(profile.dataBits)
    setStopBits(profile.stopBits)
    setParity(profile.parity)
    setFlowControl(profile.flowControl)
    setError(undefined)
  }

  const handleSaveProfile = async () => {
    const validation = validateSerialInput(portName, baudRate)
    if (validation) {
      setError(validation)
      return
    }
    const name = profileName.trim() || `${portName.trim().toUpperCase()} (${baudRate})`
    setBusy(true)
    setError(undefined)
    setNotice(undefined)
    try {
      const saved = await saveSerialProfile({
        id: selectedProfileId || undefined,
        name,
        portName: portName.trim(),
        baudRate,
        dataBits,
        stopBits,
        parity,
        flowControl,
      })
      setSelectedProfileId(saved.id)
      setProfileName(saved.name)
      setProfiles(await listSerialProfiles())
      setNotice(locale === 'en-US' ? `Saved profile "${saved.name}".` : `已保存串口配置“${saved.name}”`)
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setBusy(false)
    }
  }

  const handleDeleteProfile = async (id: string) => {
    setBusy(true)
    setError(undefined)
    try {
      await deleteSerialProfile(id)
      if (selectedProfileId === id) setSelectedProfileId('')
      setProfiles(await listSerialProfiles())
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setBusy(false)
    }
  }

  const handleConnect = async () => {
    const validation = validateSerialInput(portName, baudRate)
    if (validation) {
      setError(validation)
      return
    }
    setBusy(true)
    setError(undefined)
    try {
      await onConnect({
        profileId: selectedProfileId || undefined,
        title: profileName.trim() || `${portName.trim().toUpperCase()} (${baudRate})`,
        portName: portName.trim(),
        baudRate,
        dataBits,
        stopBits,
        parity,
        flowControl,
      })
      onClose()
    } catch (cause) {
      setError(normalizeCommandError(cause).message)
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="dialog-backdrop" role="presentation">
      <section className="connection-dialog serial-modal" role="dialog" aria-modal="true" aria-labelledby="serial-modal-title">
        <header className="dialog-header">
          <div>
            <span className="eyebrow">{t('serialModalEyebrow')}</span>
            <h2 id="serial-modal-title">{t('serialModalTitle')}</h2>
            <p>{locale === 'en-US' ? 'Connect to local COM ports with configurable baud rate, framing, and flow control.' : '枚举并连接本机 COM 串口设备，支持波特率、帧格式与流控配置。'}</p>
          </div>
          <button className="dialog-close" type="button" onClick={onClose} disabled={busy} aria-label={t('close')}><Icon name="close" /></button>
        </header>

        <div className="serial-modal-body">
          <div className="serial-ports-row">
            <div className="serial-ports-head">
              <strong>{locale === 'en-US' ? `Detected Ports (${ports.length})` : `已探测串口 (${ports.length})`}</strong>
              <button type="button" className="secondary-button compact-btn" onClick={() => void loadData()} disabled={busy}>{t('refresh')}</button>
            </div>
            {ports.length === 0 ? (
              <p className="muted-hint">{t('serialNoPorts')}</p>
            ) : (
              <div className="serial-port-chips">
                {ports.map((port) => (
                  <button
                    key={port.portName}
                    type="button"
                    className={portName.trim().toUpperCase() === port.portName ? 'active' : undefined}
                    onClick={() => setPortName(port.portName)}
                    title={port.devicePath ?? port.portName}
                  >
                    <strong>{port.portName}</strong>
                    {port.description && <small>{port.description}</small>}
                  </button>
                ))}
              </div>
            )}
          </div>

          {profiles.profiles.length > 0 && (
            <div className="serial-profiles-row">
              <strong>{locale === 'en-US' ? 'Saved Profiles' : '已保存串口配置'}</strong>
              <div className="serial-profile-chips">
                {profiles.profiles.map((item) => (
                  <div key={item.id} className={selectedProfileId === item.id ? 'serial-profile-chip active' : 'serial-profile-chip'}>
                    <button type="button" onClick={() => applyProfile(item)}>
                      {item.name} · {item.portName}@{item.baudRate}
                    </button>
                    <button type="button" aria-label={`${t('delete')} ${item.name}`} onClick={() => void handleDeleteProfile(item.id)}>×</button>
                  </div>
                ))}
              </div>
            </div>
          )}

          <div className="form-grid">
            <label className="form-field">
              <span>{t('serialPortLabel')}</span>
              <input value={portName} onChange={(e) => setPortName(e.target.value)} placeholder={t('serialPortPlaceholder')} />
            </label>
            <label className="form-field">
              <span>{t('serialBaudLabel')}</span>
              <input
                type="number"
                min={300}
                max={4000000}
                list="terminalt-serial-bauds"
                value={baudRate}
                onChange={(e) => setBaudRate(Number(e.target.value))}
              />
              <datalist id="terminalt-serial-bauds">
                {SERIAL_BAUD_PRESETS.map((preset) => <option key={preset} value={preset} />)}
              </datalist>
            </label>
            <label className="form-field">
              <span>{t('serialDataBitsLabel')}</span>
              <select value={dataBits} onChange={(e) => setDataBits(e.target.value as SerialDataBits)}>
                <option value="eight">8</option>
                <option value="seven">7</option>
                <option value="six">6</option>
                <option value="five">5</option>
              </select>
            </label>
            <label className="form-field">
              <span>{t('serialStopBitsLabel')}</span>
              <select value={stopBits} onChange={(e) => setStopBits(e.target.value as SerialStopBits)}>
                <option value="one">1</option>
                <option value="two">2</option>
              </select>
            </label>
            <label className="form-field">
              <span>{t('serialParityLabel')}</span>
              <select value={parity} onChange={(e) => setParity(e.target.value as SerialParity)}>
                <option value="none">None</option>
                <option value="even">Even</option>
                <option value="odd">Odd</option>
              </select>
            </label>
            <label className="form-field">
              <span>{t('serialFlowControlLabel')}</span>
              <select value={flowControl} onChange={(e) => setFlowControl(e.target.value as SerialFlowControl)}>
                <option value="none">None</option>
                <option value="hardware">RTS / CTS</option>
                <option value="software">XON / XOFF</option>
              </select>
            </label>
          </div>

          <label className="form-field">
            <span>{t('serialProfileNameLabel')}</span>
            <input value={profileName} onChange={(e) => setProfileName(e.target.value)} maxLength={64} placeholder={locale === 'en-US' ? 'e.g. Core Switch Console' : '例如：核心交换机串口'} />
          </label>
        </div>

        {error && <div className="connection-error" role="alert"><strong>{error}</strong></div>}
        {notice && <div className="test-success" role="status"><Icon name="shield" />{notice}</div>}

        <footer className="dialog-actions">
          <button className="secondary-button" type="button" onClick={onClose} disabled={busy}>{t('cancel')}</button>
          <button className="secondary-button" type="button" onClick={() => void handleSaveProfile()} disabled={busy}>{t('serialSaveProfile')}</button>
          <button className="primary-button" type="button" onClick={() => void handleConnect()} disabled={busy}>{t('serialConnectAction')}</button>
        </footer>
      </section>
    </div>
  )
}
