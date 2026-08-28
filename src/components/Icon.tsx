import type { ReactNode, SVGProps } from 'react'

export type IconName =
  | 'connection'
  | 'settings'
  | 'search'
  | 'plus'
  | 'terminal'
  | 'server'
  | 'shield'
  | 'folder'
  | 'close'
  | 'chevron'
  | 'key'
  | 'tunnel'
  | 'menu'

const paths: Record<IconName, ReactNode> = {
  connection: <><path d="M9.5 14.5l5-5"/><path d="M7 17a3 3 0 010-4.24l2-2a3 3 0 014.24 0"/><path d="M17 7a3 3 0 010 4.24l-2 2a3 3 0 01-4.24 0"/></>,
  settings: <><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 00.34 1.88l.06.06-2.83 2.83-.06-.06A1.7 1.7 0 0015 19.4a1.7 1.7 0 00-1 .6 1.7 1.7 0 00-.4 1.1V21h-4v-.09A1.7 1.7 0 008.6 19.4a1.7 1.7 0 00-1.88.34l-.06.06-2.83-2.83.06-.06A1.7 1.7 0 004.6 15a1.7 1.7 0 00-.6-1 1.7 1.7 0 00-1.1-.4H3v-4h.09A1.7 1.7 0 004.6 8.6a1.7 1.7 0 00-.34-1.88l-.06-.06 2.83-2.83.06.06A1.7 1.7 0 009 4.6a1.7 1.7 0 001-.6 1.7 1.7 0 00.4-1.1V3h4v.09A1.7 1.7 0 0015.4 4.6a1.7 1.7 0 001.88-.34l.06-.06 2.83 2.83-.06.06A1.7 1.7 0 0019.4 9a1.7 1.7 0 00.6 1 1.7 1.7 0 001.1.4h.09v4h-.09a1.7 1.7 0 00-1.7.6z"/></>,
  search: <><circle cx="11" cy="11" r="6"/><path d="M16 16l4 4"/></>,
  plus: <><path d="M12 5v14M5 12h14"/></>,
  terminal: <><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 9l3 3-3 3M13 15h4"/></>,
  server: <><rect x="4" y="4" width="16" height="6" rx="2"/><rect x="4" y="14" width="16" height="6" rx="2"/><path d="M8 7h.01M8 17h.01"/></>,
  shield: <path d="M12 3l7 3v5c0 4.6-2.9 8-7 10-4.1-2-7-5.4-7-10V6l7-3z"/>,
  folder: <path d="M3 6.5A1.5 1.5 0 014.5 5H9l2 2h8.5A1.5 1.5 0 0121 8.5v9a1.5 1.5 0 01-1.5 1.5h-15A1.5 1.5 0 013 17.5v-11z"/>,
  close: <path d="M7 7l10 10M17 7L7 17"/>,
  chevron: <path d="M9 18l6-6-6-6"/>,
  key: <><circle cx="8" cy="15" r="4"/><path d="M11 12l8-8M15 8l2 2M17 6l2 2"/></>,
  tunnel: <><path d="M4 19V9a8 8 0 0116 0v10"/><path d="M8 19V9a4 4 0 018 0v10M2 19h20"/></>,
  menu: <path d="M4 7h16M4 12h16M4 17h16"/>,
}

export function Icon({ name, ...props }: SVGProps<SVGSVGElement> & { name: IconName }) {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" {...props}>
      {paths[name]}
    </svg>
  )
}
