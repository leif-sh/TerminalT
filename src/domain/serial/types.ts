export type SerialDataBits = 'five' | 'six' | 'seven' | 'eight'
export type SerialStopBits = 'one' | 'two'
export type SerialParity = 'none' | 'odd' | 'even'
export type SerialFlowControl = 'none' | 'software' | 'hardware'

export interface SerialPortInfo {
  portName: string
  description?: string
  devicePath?: string
}

export interface SerialProfile {
  id: string
  name: string
  portName: string
  baudRate: number
  dataBits: SerialDataBits
  stopBits: SerialStopBits
  parity: SerialParity
  flowControl: SerialFlowControl
  createdAt: string
  updatedAt: string
}

export interface SerialProfileSnapshot {
  schemaVersion: number
  profiles: SerialProfile[]
}

export interface SaveSerialProfileRequest {
  id?: string
  name: string
  portName: string
  baudRate: number
  dataBits: SerialDataBits
  stopBits: SerialStopBits
  parity: SerialParity
  flowControl: SerialFlowControl
}

export interface StartSerialSessionRequest {
  profileId?: string
  title?: string
  portName: string
  baudRate: number
  dataBits: SerialDataBits
  stopBits: SerialStopBits
  parity: SerialParity
  flowControl: SerialFlowControl
}

export const SERIAL_BAUD_PRESETS: readonly number[] = [
  9600,
  19200,
  38400,
  57600,
  115200,
  230400,
  460800,
  921600,
]

export function validateSerialInput(portName: string, baudRate: number): string | undefined {
  const trimmed = portName.trim()
  if (!trimmed) return '请选择或输入串口名称（如 COM3）'
  if (/^com(\d+)$/i.test(trimmed)) {
    const num = Number(trimmed.slice(3))
    if (!Number.isInteger(num) || num < 1 || num > 256) {
      return 'Windows 串口仅支持 COM1～COM256'
    }
  } else if (!trimmed.startsWith('/dev/tty') && !trimmed.startsWith('/dev/cu.')) {
    return '串口名称格式无效（Windows 请使用 COM1～COM256）'
  }
  if (!Number.isInteger(baudRate) || baudRate < 300 || baudRate > 4_000_000) {
    return '波特率必须为 300～4,000,000 bps'
  }
  return undefined
}
