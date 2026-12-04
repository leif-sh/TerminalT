export type ContainerRuntimeKind = 'docker' | 'kubernetes'

export interface ContainerTarget {
  id: string
  runtime: ContainerRuntimeKind
  name: string
  subtitle: string
  status: string
  namespace?: string
  podName?: string
  containerName?: string
}

export interface ContainerDiscoveryResult {
  dockerAvailable: boolean
  dockerError?: string
  kubernetesAvailable: boolean
  kubernetesError?: string
  targets: ContainerTarget[]
}

export interface StartContainerSessionRequest {
  runtime: ContainerRuntimeKind
  targetId: string
  namespace?: string
  podName?: string
  containerName?: string
  shell: string
  title?: string
  columns: number
  rows: number
}

export const CONTAINER_SHELL_PRESETS: readonly string[] = [
  '/bin/sh',
  '/bin/bash',
  'ash',
  'pwsh',
]

export function filterContainerTargets(
  targets: readonly ContainerTarget[],
  query: string,
): ContainerTarget[] {
  const needle = query.trim().toLocaleLowerCase()
  if (!needle) return [...targets]
  return targets.filter((item) =>
    [
      item.name,
      item.subtitle,
      item.status,
      item.runtime,
      item.namespace ?? '',
      item.podName ?? '',
      item.containerName ?? '',
    ].some((field) => field.toLocaleLowerCase().includes(needle)),
  )
}
