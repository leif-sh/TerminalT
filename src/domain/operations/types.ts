export interface QuickCommandParameter { key: string; label: string; required: boolean; secret: boolean; defaultValue?: string }
export interface QuickCommand { id: string; groupId: string; name: string; command: string; description?: string; parameters: QuickCommandParameter[]; updatedAt: string }
export interface QuickCommandGroup { id: string; name: string }
export interface QuickCommandSnapshot { schemaVersion: number; groups: QuickCommandGroup[]; commands: QuickCommand[] }
export interface CommandRenderResult { text: string; secretValues: string[] }
export interface ServerMetricsSnapshot { sessionId: string; capturedAt: string; uptimeSeconds?: number; load?: [number, number, number]; memory?: { total: number; used: number; available: number } }
export interface RemoteTextFile {
  path: string
  content: string
  size: number
  totalSize: number
  truncated: boolean
  readOnly: boolean
  lineEnding: 'lf' | 'crlf' | 'mixed'
  encoding: 'utf-8' | 'utf-8-bom'
  modifiedAt?: string
  permissionMode?: number
  version: string
}

export function renderQuickCommand(command: QuickCommand, values: Record<string, string>): CommandRenderResult {
  const declared = new Map(command.parameters.map((parameter) => [parameter.key, parameter]))
  const secretValues: string[] = []
  const text = command.command.replace(/\$\{([^}]+)\}/g, (_, key: string) => {
    const parameter = declared.get(key)
    if (!parameter) throw operationError('QUICK-COMMAND-TEMPLATE-INVALID', `未声明参数：${key}`)
    const value = values[key] ?? parameter.defaultValue ?? ''
    if (parameter.required && !value) throw operationError('QUICK-COMMAND-PARAMETER-MISSING', `请填写“${parameter.label}”`)
    if (parameter.secret && value) secretValues.push(value)
    return value
  })
  return { text, secretValues }
}

export function parseParameters(command: string, prior: QuickCommandParameter[] = []): QuickCommandParameter[] {
  const priorByKey = new Map(prior.map((item) => [item.key, item]))
  const keys = [...command.matchAll(/\$\{([A-Za-z0-9_]+)\}/g)].map((match) => match[1])
  const unmatchedTemplate = command.replace(/\$\{[A-Za-z0-9_]+\}/g, '').includes('${')
  if (unmatchedTemplate) {
    throw operationError('QUICK-COMMAND-TEMPLATE-INVALID', '参数只支持 ${name}，不支持表达式或命令替换')
  }
  return [...new Set(keys)].map((key) => priorByKey.get(key) ?? { key, label: key, required: true, secret: false })
}

function operationError(code: string, message: string): Error & { code: string } { return Object.assign(new Error(message), { code }) }
