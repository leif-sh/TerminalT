const MAX_OSC7_PATH_LENGTH = 4096

/**
 * Parses and strictly normalizes an untrusted OSC 7 terminal CWD payload
 * (e.g. `file://host/var/log/app%20logs/../nginx`) into an absolute POSIX path.
 * Returns undefined if the payload is malformed, uses a non-file scheme, or contains unsafe bytes.
 */
export function parseOsc7Path(payload: string): string | undefined {
  if (!payload || payload.length > MAX_OSC7_PATH_LENGTH * 2) return undefined
  if (!payload.toLowerCase().startsWith('file://')) return undefined

  const withoutScheme = payload.slice('file://'.length)
  const firstSlash = withoutScheme.indexOf('/')
  if (firstSlash === -1) return undefined

  const rawPath = withoutScheme.slice(firstSlash)
  if (!rawPath || rawPath.includes('\0') || rawPath.includes('\\')) return undefined

  let decoded: string
  try {
    decoded = decodeURIComponent(rawPath)
  } catch {
    return undefined
  }

  if (!decoded.startsWith('/') || decoded.length > MAX_OSC7_PATH_LENGTH) return undefined
  for (let index = 0; index < decoded.length; index += 1) {
    const code = decoded.charCodeAt(index)
    if (code < 0x20 || code === 0x7f || decoded[index] === '\\') {
      return undefined
    }
  }

  const segments: string[] = []
  for (const part of decoded.split('/')) {
    if (!part || part === '.') continue
    if (part === '..') {
      segments.pop()
      continue
    }
    segments.push(part)
  }
  const normalized = `/${segments.join('/')}`
  return normalized.length <= MAX_OSC7_PATH_LENGTH ? normalized : undefined
}
