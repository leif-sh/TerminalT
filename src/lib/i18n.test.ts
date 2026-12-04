import { afterEach, describe, expect, it } from 'vitest'
import {
  getCurrentLocale,
  i18nCatalogs,
  localizeErrorMessage,
  setLocale,
  t,
} from './i18n'

describe('i18n', () => {
  afterEach(() => {
    setLocale('zh-CN')
  })

  it('keeps zh-CN and en-US catalogs aligned with non-empty strings', () => {
    const zhKeys = Object.keys(i18nCatalogs['zh-CN']).sort()
    const enKeys = Object.keys(i18nCatalogs['en-US']).sort()
    expect(enKeys).toEqual(zhKeys)
    for (const key of zhKeys) {
      const typed = key as keyof typeof i18nCatalogs['zh-CN']
      expect(i18nCatalogs['zh-CN'][typed].trim().length).toBeGreaterThan(0)
      expect(i18nCatalogs['en-US'][typed].trim().length).toBeGreaterThan(0)
    }
  })

  it('switches locale dynamically and translates UI strings', () => {
    expect(getCurrentLocale()).toBe('zh-CN')
    expect(t('connections')).toBe('连接')
    setLocale('en-US')
    expect(getCurrentLocale()).toBe('en-US')
    expect(t('connections')).toBe('Hosts')
    expect(t('serialConsole')).toBe('Serial')
  })

  it('maps backend error codes in en-US and preserves Chinese fallback in zh-CN', () => {
    expect(localizeErrorMessage('SERIAL-BUSY', '串口占用', 'zh-CN')).toBe('串口占用')
    expect(localizeErrorMessage('SERIAL-BUSY', '串口占用', 'en-US')).toContain('serial port')
    expect(localizeErrorMessage('AUTH-CERT-INVALID', '证书无效', 'en-US')).toContain('certificate')
    expect(localizeErrorMessage('DESKTOP-HOTKEY-REGISTER-FAILED', '热键冲突', 'en-US')).toContain('hotkey')
    expect(localizeErrorMessage('CONTAINER-CLI-UNAVAILABLE', 'CLI 缺失', 'en-US')).toContain('docker')
    expect(localizeErrorMessage('UNKNOWN-NEW-CODE', '原始消息', 'en-US')).toBe('原始消息')
  })
})
