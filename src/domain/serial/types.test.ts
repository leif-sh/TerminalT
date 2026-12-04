import { describe, expect, it } from 'vitest'
import { SERIAL_BAUD_PRESETS, validateSerialInput } from './types'

describe('serial domain types', () => {
  it('validates COM ports and baud rates cleanly', () => {
    expect(SERIAL_BAUD_PRESETS).toContain(115200)
    expect(validateSerialInput('COM3', 115200)).toBeUndefined()
    expect(validateSerialInput('com12', 9600)).toBeUndefined()
    expect(validateSerialInput('', 115200)).toBeDefined()
    expect(validateSerialInput('COM0', 115200)).toBeDefined()
    expect(validateSerialInput('COM257', 115200)).toBeDefined()
    expect(validateSerialInput('COM3', 200)).toBeDefined()
    expect(validateSerialInput('COM3', 4_500_000)).toBeDefined()
  })
})
