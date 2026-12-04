import type { EnvironmentTag } from '../../domain/connection/types'
import type { AppLocale } from '../../lib/i18n'

export type PaletteItemKind = 'connection' | 'local' | 'tab' | 'command' | 'action'

export interface PaletteItem {
  id: string
  kind: PaletteItemKind
  title: string
  subtitle?: string
  badge?: string
  shortcut?: string
  environmentTag?: EnvironmentTag
  keywords?: string
  run: () => void
}

export const PALETTE_KIND_LABEL: Record<PaletteItemKind, Record<AppLocale, string>> = {
  tab: { 'zh-CN': '活动标签', 'en-US': 'Tab' },
  local: { 'zh-CN': '本地/设备', 'en-US': 'Local/Dev' },
  connection: { 'zh-CN': '连接资产', 'en-US': 'Host' },
  command: { 'zh-CN': '快速命令', 'en-US': 'Snippet' },
  action: { 'zh-CN': '工作区操作', 'en-US': 'Action' },
}

function fuzzySubsequenceScore(text: string, query: string): number {
  let qi = 0
  let consecutive = 0
  let score = 0
  for (let i = 0; i < text.length && qi < query.length; i += 1) {
    if (text[i] === query[qi]) {
      qi += 1
      consecutive += 1
      score += 2 + consecutive
    } else {
      consecutive = 0
    }
  }
  return qi === query.length ? score : 0
}

export function scorePaletteItem(item: Pick<PaletteItem, 'title' | 'subtitle' | 'keywords'>, query: string): number {
  const normalized = query.trim().toLowerCase()
  if (!normalized) return 1
  const title = item.title.toLowerCase()
  const subtitle = (item.subtitle ?? '').toLowerCase()
  const keywords = (item.keywords ?? '').toLowerCase()
  if (title === normalized) return 200
  if (title.startsWith(normalized)) return 140
  if (title.includes(normalized)) return 100
  if (subtitle.includes(normalized)) return 65
  if (keywords.includes(normalized)) return 45
  const fuzzy = fuzzySubsequenceScore(`${title} ${subtitle}`, normalized)
  return fuzzy > 0 ? Math.min(40, 15 + fuzzy) : 0
}

export function filterPaletteItems<T extends Pick<PaletteItem, 'title' | 'subtitle' | 'keywords'>>(
  items: readonly T[],
  query: string,
): T[] {
  const normalized = query.trim()
  if (!normalized) return [...items]
  return items
    .map((item, index) => ({ item, index, score: scorePaletteItem(item, normalized) }))
    .filter((entry) => entry.score > 0)
    .sort((left, right) => right.score - left.score || left.index - right.index)
    .map((entry) => entry.item)
}
