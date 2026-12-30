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
  | 'more'
  | 'layout'
  | 'sliders'
  | 'command'
  | 'chevronDown'
  | 'plug'
  | 'box'
  | 'log'
  | 'download'
  | 'minimize'
  | 'maximize'
  | 'restore'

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
  more: <><circle cx="5" cy="12" r="1.4" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1.4" fill="currentColor" stroke="none"/><circle cx="19" cy="12" r="1.4" fill="currentColor" stroke="none"/></>,
  layout: <><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M12 4v16M3 12h9"/></>,
  sliders: <><path d="M4 7h10M18 7h2M4 17h4M12 17h8"/><circle cx="16" cy="7" r="2"/><circle cx="10" cy="17" r="2"/></>,
  command: <path d="M18 3a3 3 0 00-3 3v12a3 3 0 103-3H6a3 3 0 103 3V6a3 3 0 10-3 3h12a3 3 0 000-6z"/>,
  chevronDown: <path d="M6 9l6 6 6-6"/>,
  plug: <><path d="M9 7V3M15 7V3M7 7h10v3a5 5 0 01-10 0V7zM12 15v6"/></>,
  box: <><path d="M12 3l8 4.5v9L12 21l-8-4.5v-9L12 3z"/><path d="M12 12l8-4.5M12 12v9M12 12L4 7.5"/></>,
  log: <><path d="M14 3H7a2 2 0 00-2 2v14a2 2 0 002 2h10a2 2 0 002-2V8l-5-5z"/><path d="M14 3v5h5M9 13h6M9 17h4"/></>,
  download: <><path d="M12 4v11M8 11l4 4 4-4"/><path d="M5 19h14"/></>,
  minimize: <path d="M5 12h14"/>,
  maximize: <rect x="5" y="5" width="14" height="14" rx="1"/>,
  restore: <><rect x="5" y="8" width="11" height="11" rx="1"/><path d="M8 8V6a1 1 0 011-1h9a1 1 0 011 1v9a1 1 0 01-1 1h-2"/></>,
}

export function Icon({ name, ...props }: SVGProps<SVGSVGElement> & { name: IconName }) {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" {...props}>
      {paths[name]}
    </svg>
  )
}
