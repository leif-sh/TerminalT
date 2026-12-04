import { useCallback, useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { t } from '../lib/i18n'
import {
  DialogContext,
  type AlertOptions,
  type ConfirmOptions,
  type ConfirmResult,
  type PromptOptions,
} from './dialogContext'

type ActiveDialog =
  | { kind: 'confirm'; options: ConfirmOptions; resolve: (value: ConfirmResult) => void }
  | { kind: 'prompt'; options: PromptOptions; resolve: (value: string | undefined) => void }
  | { kind: 'alert'; options: AlertOptions; resolve: () => void }

export function DialogProvider({ children }: { children: ReactNode }) {
  const [queue, setQueue] = useState<ActiveDialog[]>([])
  const active = queue[0]
  const [promptValue, setPromptValue] = useState('')
  const previousFocusRef = useRef<HTMLElement | null>(null)
  const cancelButtonRef = useRef<HTMLButtonElement>(null)
  const confirmButtonRef = useRef<HTMLButtonElement>(null)
  const promptInputRef = useRef<HTMLInputElement>(null)
  const titleId = useId()
  const descId = useId()

  useEffect(() => {
    if (active) {
      if (!previousFocusRef.current && document.activeElement instanceof HTMLElement) {
        previousFocusRef.current = document.activeElement
      }
      if (active.kind === 'prompt') {
        setPromptValue(active.options.initialValue ?? '')
        window.setTimeout(() => promptInputRef.current?.focus())
      } else if (active.kind === 'confirm' && active.options.danger) {
        window.setTimeout(() => cancelButtonRef.current?.focus())
      } else {
        window.setTimeout(() => confirmButtonRef.current?.focus())
      }
      return
    }
    const previous = previousFocusRef.current
    previousFocusRef.current = null
    if (previous?.isConnected) previous.focus()
  }, [active])

  const dismiss = useCallback(() => {
    setQueue((current) => {
      const [head, ...rest] = current
      if (!head) return current
      if (head.kind === 'confirm') head.resolve(false)
      else if (head.kind === 'prompt') head.resolve(undefined)
      else head.resolve()
      return rest
    })
  }, [])

  useEffect(() => {
    if (!active) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        event.stopPropagation()
        dismiss()
      }
    }
    window.addEventListener('keydown', onKeyDown, true)
    return () => window.removeEventListener('keydown', onKeyDown, true)
  }, [active, dismiss])

  const enqueue = useCallback((entry: ActiveDialog) => {
    setQueue((current) => [...current, entry])
  }, [])

  const confirmWithExtra = useCallback((options: ConfirmOptions) => {
    return new Promise<ConfirmResult>((resolve) => {
      enqueue({ kind: 'confirm', options, resolve })
    })
  }, [enqueue])

  const confirm = useCallback(async (options: ConfirmOptions) => {
    return (await confirmWithExtra(options)) === true
  }, [confirmWithExtra])

  const prompt = useCallback((options: PromptOptions) => {
    return new Promise<string | undefined>((resolve) => {
      enqueue({ kind: 'prompt', options, resolve })
    })
  }, [enqueue])

  const alert = useCallback((options: AlertOptions) => {
    return new Promise<void>((resolve) => {
      enqueue({ kind: 'alert', options, resolve })
    })
  }, [enqueue])

  const finishConfirm = (result: ConfirmResult) => {
    setQueue((current) => {
      const [head, ...rest] = current
      if (head?.kind === 'confirm') head.resolve(result)
      return rest
    })
  }

  const finishPrompt = (event: FormEvent) => {
    event.preventDefault()
    const trimmed = promptValue.trim()
    setQueue((current) => {
      const [head, ...rest] = current
      if (head?.kind === 'prompt') head.resolve(trimmed || undefined)
      return rest
    })
  }

  const finishAlert = () => {
    setQueue((current) => {
      const [head, ...rest] = current
      if (head?.kind === 'alert') head.resolve()
      return rest
    })
  }

  return (
    <DialogContext.Provider value={{ confirm, confirmWithExtra, prompt, alert }}>
      {children}
      {active && (
        <div
          className="confirm-dialog-backdrop"
          role="presentation"
          onMouseDown={(event) => {
            if (event.target === event.currentTarget) dismiss()
          }}
        >
          {active.kind === 'prompt' ? (
            <form
              className="confirm-dialog"
              role="dialog"
              aria-modal="true"
              aria-labelledby={titleId}
              aria-describedby={active.options.message ? descId : undefined}
              onSubmit={finishPrompt}
            >
              <span className="eyebrow">{active.options.eyebrow ?? 'INPUT REQUIRED'}</span>
              <h2 id={titleId}>{active.options.title}</h2>
              {active.options.message && <p id={descId}>{active.options.message}</p>}
              <input
                ref={promptInputRef}
                value={promptValue}
                onChange={(event) => setPromptValue(event.target.value)}
                placeholder={active.options.placeholder}
                maxLength={active.options.maxLength ?? 128}
                aria-label={active.options.title}
              />
              <div className="confirm-dialog-actions">
                <button ref={cancelButtonRef} type="button" className="secondary-button" onClick={dismiss}>
                  {active.options.cancelLabel ?? t('cancel')}
                </button>
                <button ref={confirmButtonRef} type="submit" className="primary-button" disabled={!promptValue.trim()}>
                  {active.options.confirmLabel ?? t('confirm')}
                </button>
              </div>
            </form>
          ) : active.kind === 'confirm' ? (
            <div
              className={`confirm-dialog${active.options.danger ? ' danger' : ''}`}
              role="alertdialog"
              aria-modal="true"
              aria-labelledby={titleId}
              aria-describedby={descId}
            >
              <span className="eyebrow">{active.options.eyebrow ?? (active.options.danger ? 'DANGER CONFIRMATION' : 'CONFIRM ACTION')}</span>
              <h2 id={titleId}>{active.options.title}</h2>
              <p id={descId}>{active.options.message}</p>
              {active.options.codePreview && <pre className="confirm-dialog-preview">{active.options.codePreview}</pre>}
              <div className="confirm-dialog-actions">
                <button ref={cancelButtonRef} type="button" className="secondary-button" onClick={() => finishConfirm(false)}>
                  {active.options.cancelLabel ?? t('cancel')}
                </button>
                {active.options.extraActionLabel && (
                  <button type="button" className="secondary-button" onClick={() => finishConfirm('extra')}>
                    {active.options.extraActionLabel}
                  </button>
                )}
                <button
                  ref={confirmButtonRef}
                  type="button"
                  className={active.options.danger ? 'danger-button' : 'primary-button'}
                  onClick={() => finishConfirm(true)}
                >
                  {active.options.confirmLabel ?? t('confirm')}
                </button>
              </div>
            </div>
          ) : (
            <div
              className="confirm-dialog"
              role="alertdialog"
              aria-modal="true"
              aria-labelledby={titleId}
              aria-describedby={descId}
            >
              <span className="eyebrow">{active.options.eyebrow ?? 'NOTICE'}</span>
              <h2 id={titleId}>{active.options.title}</h2>
              <p id={descId}>{active.options.message}</p>
              <div className="confirm-dialog-actions">
                <button ref={confirmButtonRef} type="button" className="primary-button" onClick={finishAlert}>
                  {active.options.confirmLabel ?? t('acknowledge')}
                </button>
              </div>
            </div>
          )}
        </div>
      )}
    </DialogContext.Provider>
  )
}

