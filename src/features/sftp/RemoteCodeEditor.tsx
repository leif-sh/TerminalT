import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Compartment, EditorState, type Extension } from '@codemirror/state'
import { EditorView, highlightActiveLine, highlightActiveLineGutter, keymap, lineNumbers } from '@codemirror/view'
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands'
import { bracketMatching, HighlightStyle, StreamLanguage, syntaxHighlighting } from '@codemirror/language'
import { openSearchPanel, search, searchKeymap } from '@codemirror/search'
import { tags } from '@lezer/highlight'
import { useDialog } from '../../components/dialogContext'
import type { RemoteTextFile } from '../../domain/operations/types'
import { normalizeCommandError, saveRemoteText } from '../../lib/ipc'
import { convertLineEnding, detectEditorLanguage, detectLineEnding, type EditorLanguageId } from './viewState'

interface RemoteCodeEditorProps {
  sessionId: string
  file: RemoteTextFile
  onChange: (file: RemoteTextFile) => void
  onClose: () => void
  onOpenExternal: (path: string) => Promise<void>
  onError: (cause: unknown) => void
}

const LANGUAGE_LABELS: Record<EditorLanguageId, string> = {
  javascript: 'JavaScript',
  typescript: 'TypeScript',
  json: 'JSON',
  python: 'Python',
  yaml: 'YAML',
  xml: 'XML',
  html: 'HTML',
  css: 'CSS',
  markdown: 'Markdown',
  sql: 'SQL',
  rust: 'Rust',
  shell: 'Shell',
  nginx: 'Nginx',
  toml: 'TOML',
  ini: 'INI / Env',
  dockerfile: 'Dockerfile',
  plaintext: '纯文本',
}

const languageExtensionCache = new Map<EditorLanguageId, Promise<Extension>>()

async function loadLanguageExtension(language: EditorLanguageId): Promise<Extension> {
  if (language === 'plaintext') return []
  const cached = languageExtensionCache.get(language)
  if (cached) return cached

  const loader = (async (): Promise<Extension> => {
    switch (language) {
      case 'javascript': {
        const { javascript } = await import('@codemirror/lang-javascript')
        return javascript({ jsx: true })
      }
      case 'typescript': {
        const { javascript } = await import('@codemirror/lang-javascript')
        return javascript({ jsx: true, typescript: true })
      }
      case 'json': {
        const { json } = await import('@codemirror/lang-json')
        return json()
      }
      case 'python': {
        const { python } = await import('@codemirror/lang-python')
        return python()
      }
      case 'yaml': {
        const { yaml } = await import('@codemirror/lang-yaml')
        return yaml()
      }
      case 'xml': {
        const { xml } = await import('@codemirror/lang-xml')
        return xml()
      }
      case 'html': {
        const { html } = await import('@codemirror/lang-html')
        return html()
      }
      case 'css': {
        const { css } = await import('@codemirror/lang-css')
        return css()
      }
      case 'markdown': {
        const { markdown } = await import('@codemirror/lang-markdown')
        return markdown()
      }
      case 'sql': {
        const { sql } = await import('@codemirror/lang-sql')
        return sql()
      }
      case 'rust': {
        const { rust } = await import('@codemirror/lang-rust')
        return rust()
      }
      case 'shell': {
        const { shell } = await import('@codemirror/legacy-modes/mode/shell')
        return StreamLanguage.define(shell)
      }
      case 'nginx': {
        const { nginx } = await import('@codemirror/legacy-modes/mode/nginx')
        return StreamLanguage.define(nginx)
      }
      case 'toml': {
        const { toml } = await import('@codemirror/legacy-modes/mode/toml')
        return StreamLanguage.define(toml)
      }
      case 'ini': {
        const { properties } = await import('@codemirror/legacy-modes/mode/properties')
        return StreamLanguage.define(properties)
      }
      case 'dockerfile': {
        const { dockerFile } = await import('@codemirror/legacy-modes/mode/dockerfile')
        return StreamLanguage.define(dockerFile)
      }
    }
  })().catch(() => {
    languageExtensionCache.delete(language)
    return []
  })

  languageExtensionCache.set(language, loader)
  return loader
}

const terminalEditorTheme = EditorView.theme(
  {
    '&': {
      height: '100%',
      color: '#d4e1f2',
      backgroundColor: '#030a14',
      fontFamily: "'Cascadia Code', 'JetBrains Mono', Consolas, monospace",
      fontSize: '12.5px',
    },
    '.cm-scroller': {
      overflow: 'auto',
      lineHeight: '1.6',
      scrollbarColor: '#29496e #030a14',
      scrollbarWidth: 'thin',
    },
    '.cm-content': {
      caretColor: '#5f8cff',
      padding: '10px 0',
    },
    '.cm-cursor, .cm-dropCursor': {
      borderLeftColor: '#5f8cff',
      borderLeftWidth: '2px',
    },
    '&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection': {
      backgroundColor: 'rgba(52, 120, 229, 0.32)',
    },
    '.cm-gutters': {
      backgroundColor: '#050d1a',
      color: '#4e6785',
      borderRight: '1px solid rgba(62, 102, 153, 0.24)',
      minWidth: '46px',
    },
    '.cm-activeLineGutter': {
      backgroundColor: 'rgba(39, 82, 138, 0.24)',
      color: '#9ec0ea',
    },
    '.cm-activeLine': {
      backgroundColor: 'rgba(26, 56, 97, 0.22)',
    },
    '.cm-matchingBracket': {
      backgroundColor: 'rgba(50, 215, 168, 0.2)',
      outline: '1px solid rgba(50, 215, 168, 0.45)',
    },
    '.cm-panels': {
      backgroundColor: '#071324',
      color: '#cad8ea',
      borderBottom: '1px solid rgba(65, 111, 170, 0.34)',
    },
    '.cm-panel.cm-search': {
      padding: '8px 12px',
      display: 'flex',
      flexWrap: 'wrap',
      gap: '6px',
      alignItems: 'center',
    },
    '.cm-panel.cm-search input, .cm-panel.cm-search button': {
      fontSize: '11px',
      borderRadius: '5px',
    },
    '.cm-panel.cm-search input': {
      backgroundColor: '#040a14',
      color: '#dce8f6',
      border: '1px solid rgba(65, 111, 170, 0.4)',
      padding: '4px 8px',
    },
    '.cm-panel.cm-search button': {
      backgroundColor: 'rgba(22, 50, 86, 0.65)',
      color: '#b7cde8',
      border: '1px solid rgba(65, 111, 170, 0.35)',
      padding: '4px 9px',
      cursor: 'pointer',
    },
    '.cm-panel.cm-search label': {
      display: 'inline-flex',
      alignItems: 'center',
      gap: '4px',
      fontSize: '10px',
      color: '#8aa2be',
    },
  },
  { dark: true },
)

const terminalHighlightStyle = HighlightStyle.define([
  { tag: tags.keyword, color: '#7aa2f7' },
  { tag: [tags.name, tags.deleted, tags.character, tags.propertyName, tags.macroName], color: '#c0caf5' },
  { tag: [tags.function(tags.variableName), tags.labelName], color: '#7dcfff' },
  { tag: [tags.color, tags.constant(tags.name), tags.standard(tags.name)], color: '#ff9e64' },
  { tag: [tags.definition(tags.name), tags.separator], color: '#a9b1d6' },
  { tag: [tags.typeName, tags.className, tags.number, tags.changed, tags.annotation, tags.modifier, tags.self, tags.namespace], color: '#fbbf24' },
  { tag: [tags.operator, tags.operatorKeyword, tags.url, tags.escape, tags.regexp, tags.link], color: '#22d3ee' },
  { tag: [tags.meta, tags.comment], color: '#58708f', fontStyle: 'italic' },
  { tag: tags.strong, fontWeight: 'bold' },
  { tag: tags.emphasis, fontStyle: 'italic' },
  { tag: tags.strikethrough, textDecoration: 'line-through' },
  { tag: tags.string, color: '#32d7a8' },
  { tag: tags.bool, color: '#bb9af7' },
  { tag: tags.invalid, color: '#fb7185' },
])

function formatBytes(size: number): string {
  if (size < 1024) return `${size} B`
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`
  return `${(size / 1024 / 1024).toFixed(2)} MB`
}

export function RemoteCodeEditor({
  sessionId,
  file,
  onChange,
  onClose,
  onOpenExternal,
  onError,
}: RemoteCodeEditorProps) {
  const dialog = useDialog()
  const [content, setContent] = useState(file.content)
  const [saving, setSaving] = useState(false)
  const [openingExternal, setOpeningExternal] = useState(false)
  const [cursor, setCursor] = useState({ line: 1, col: 1 })

  const hostRef = useRef<HTMLDivElement>(null)
  const viewRef = useRef<EditorView | undefined>(undefined)
  const readOnlyCompartment = useRef(new Compartment())
  const languageCompartment = useRef(new Compartment())
  const saveRef = useRef<(overwrite?: boolean) => Promise<void>>(async () => {})
  const fileRef = useRef(file)
  fileRef.current = file

  const readOnly = Boolean(file.readOnly || file.truncated)
  const dirty = !readOnly && content !== file.content
  const language = useMemo(() => detectEditorLanguage(file.path), [file.path])
  const currentEol = useMemo(() => detectLineEnding(content), [content])

  const save = useCallback(async (overwrite = false) => {
    const activeFile = fileRef.current
    if (activeFile.readOnly || activeFile.truncated) return
    const latestContent = viewRef.current?.state.doc.toString() ?? content
    setSaving(true)
    try {
      const saved = await saveRemoteText(sessionId, { ...activeFile, content: latestContent }, overwrite)
      onChange(saved)
      setContent(saved.content)
    } catch (cause) {
      const error = normalizeCommandError(cause)
      if (
        error.code === 'REMOTE-EDIT-CONFLICT'
        && await dialog.confirm({
          title: '远端文件冲突',
          message: '远端文件在打开后已被其他进程修改。确认强制覆盖远端版本？',
          confirmLabel: '覆盖远端',
          danger: true,
        })
      ) {
        await save(true)
        return
      }
      onError(cause)
    } finally {
      setSaving(false)
    }
  }, [content, dialog, onChange, onError, sessionId])

  saveRef.current = save

  useEffect(() => {
    setContent(file.content)
    const view = viewRef.current
    if (!view) return
    const currentText = view.state.doc.toString()
    if (currentText !== file.content) {
      view.dispatch({
        changes: { from: 0, to: currentText.length, insert: file.content },
      })
    }
  }, [file.path, file.version, file.content])

  useEffect(() => {
    const host = hostRef.current
    if (!host) return

    const readOnlyExt = [
      EditorState.readOnly.of(readOnly),
      EditorView.editable.of(!readOnly),
    ]

    const state = EditorState.create({
      doc: file.content,
      extensions: [
        lineNumbers(),
        highlightActiveLineGutter(),
        highlightActiveLine(),
        bracketMatching(),
        history(),
        search({ top: true }),
        terminalEditorTheme,
        syntaxHighlighting(terminalHighlightStyle),
        readOnlyCompartment.current.of(readOnlyExt),
        languageCompartment.current.of([]),
        keymap.of([
          ...defaultKeymap,
          ...historyKeymap,
          ...searchKeymap,
          indentWithTab,
          {
            key: 'Mod-s',
            preventDefault: true,
            run: () => {
              void saveRef.current()
              return true
            },
          },
        ]),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) {
            setContent(update.state.doc.toString())
          }
          if (update.selectionSet || update.docChanged) {
            const head = update.state.selection.main.head
            const lineInfo = update.state.doc.lineAt(head)
            setCursor({ line: lineInfo.number, col: head - lineInfo.from + 1 })
          }
        }),
      ],
    })

    const view = new EditorView({ state, parent: host })
    viewRef.current = view
    view.focus()

    return () => {
      view.destroy()
      viewRef.current = undefined
    }
    // Re-create only when switching target file path
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [file.path])

  useEffect(() => {
    const view = viewRef.current
    if (!view) return
    view.dispatch({
      effects: [
        readOnlyCompartment.current.reconfigure([
          EditorState.readOnly.of(readOnly),
          EditorView.editable.of(!readOnly),
        ]),
      ],
    })
  }, [readOnly, file.path])

  useEffect(() => {
    let cancelled = false
    void loadLanguageExtension(language).then((extension) => {
      if (cancelled || !viewRef.current) return
      viewRef.current.dispatch({
        effects: [languageCompartment.current.reconfigure(extension)],
      })
    })
    return () => {
      cancelled = true
    }
  }, [language, file.path])

  const close = async () => {
    if (
      !dirty
      || await dialog.confirm({
        title: '放弃未保存修改',
        message: '当前远程编辑内容尚未保存，关闭将丢失修改。',
        confirmLabel: '放弃并关闭',
        danger: true,
      })
    ) {
      onClose()
    }
  }

  const toggleLineEnding = () => {
    if (readOnly || !viewRef.current) return
    const nextTarget: 'lf' | 'crlf' = currentEol === 'crlf' ? 'lf' : 'crlf'
    const currentText = viewRef.current.state.doc.toString()
    const converted = convertLineEnding(currentText, nextTarget)
    if (converted === currentText) return
    viewRef.current.dispatch({
      changes: { from: 0, to: currentText.length, insert: converted },
    })
    setContent(converted)
  }

  const launchExternal = async () => {
    if (readOnly) return
    if (
      dirty
      && !(await dialog.confirm({
        title: '存在未保存修改',
        message: '内置编辑器尚有未保存修改；改用外部编辑器打开将加载远端当前版本。是否继续？',
        confirmLabel: '继续外部打开',
      }))
    ) {
      return
    }
    setOpeningExternal(true)
    try {
      await onOpenExternal(file.path)
      onClose()
    } catch (cause) {
      onError(cause)
    } finally {
      setOpeningExternal(false)
    }
  }

  return (
    <div className="remote-editor-backdrop" role="presentation">
      <section
        className="remote-editor remote-code-editor"
        role="dialog"
        aria-modal="true"
        aria-label={`编辑 ${file.path}`}
      >
        <header>
          <div>
            <span className="eyebrow">REMOTE CODE EDITOR · {LANGUAGE_LABELS[language]}</span>
            <strong>{file.path}</strong>
            <small>
              {formatBytes(file.totalSize || file.size)} · 权限 {file.permissionMode?.toString(8).padStart(3, '0') ?? '---'} · {file.modifiedAt ? new Date(file.modifiedAt).toLocaleString() : '—'}
            </small>
          </div>
          <div className="remote-editor-header-actions">
            <button
              type="button"
              onClick={() => {
                if (viewRef.current) {
                  openSearchPanel(viewRef.current)
                  viewRef.current.focus()
                }
              }}
              title="查找与替换 (Ctrl+F)"
            >
              查找/替换
            </button>
            {!readOnly && (
              <button
                type="button"
                disabled={openingExternal}
                onClick={() => void launchExternal()}
                title="下载到安全临时目录并用本机外部编辑器打开，保存后自动同步回远端"
              >
                {openingExternal ? '启动中…' : '外部编辑'}
              </button>
            )}
            <button type="button" className="close-x" onClick={() => void close()} aria-label="关闭编辑器">×</button>
          </div>
        </header>

        {readOnly && (
          <div className="remote-editor-readonly-banner" role="status">
            只读预览：远端文件总大小为 {formatBytes(file.totalSize)}，已安全截断并仅加载前 1 MiB 内容（禁止保存以防止截断覆盖）。
          </div>
        )}

        <div ref={hostRef} className="remote-codemirror-host" />

        <footer>
          <span className="remote-editor-status">
            {readOnly ? '只读预览' : dirty ? '● 未保存' : '已保存'} · 行 {cursor.line}, 列 {cursor.col}
          </span>
          <span className="remote-editor-badges">
            <span className="editor-pill">{file.encoding === 'utf-8-bom' ? 'UTF-8 BOM' : 'UTF-8'}</span>
            <button
              type="button"
              className="editor-pill interactive"
              disabled={readOnly}
              onClick={toggleLineEnding}
              title={readOnly ? '只读模式不可切换换行符' : '点击切换 LF / CRLF 换行符'}
            >
              {currentEol.toUpperCase()}
            </button>
          </span>
          <button type="button" onClick={() => void close()}>关闭</button>
          {!readOnly && (
            <button
              type="button"
              className="primary-save"
              disabled={!dirty || saving}
              onClick={() => void save()}
            >
              {saving ? '保存中…' : '原子保存 (Ctrl+S)'}
            </button>
          )}
        </footer>
      </section>
    </div>
  )
}
