import { createContext, useContext } from 'react'

export interface ConfirmOptions {
  title: string
  message: string
  eyebrow?: string
  confirmLabel?: string
  cancelLabel?: string
  danger?: boolean
  extraActionLabel?: string
  codePreview?: string
}

export interface PromptOptions {
  title: string
  message?: string
  eyebrow?: string
  initialValue?: string
  placeholder?: string
  maxLength?: number
  confirmLabel?: string
  cancelLabel?: string
}

export interface AlertOptions {
  title: string
  message: string
  eyebrow?: string
  confirmLabel?: string
}

export type ConfirmResult = boolean | 'extra'

export interface DialogContextValue {
  confirm: (options: ConfirmOptions) => Promise<boolean>
  confirmWithExtra: (options: ConfirmOptions) => Promise<ConfirmResult>
  prompt: (options: PromptOptions) => Promise<string | undefined>
  alert: (options: AlertOptions) => Promise<void>
}

export const DialogContext = createContext<DialogContextValue | undefined>(undefined)

export function useDialog(): DialogContextValue {
  const value = useContext(DialogContext)
  if (!value) throw new Error('useDialog must be used inside DialogProvider')
  return value
}
