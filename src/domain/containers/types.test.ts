import { describe, expect, it } from 'vitest'
import { CONTAINER_SHELL_PRESETS, filterContainerTargets, type ContainerTarget } from './types'

describe('container domain types', () => {
  it('filters docker and kubernetes targets by keyword', () => {
    const targets: ContainerTarget[] = [
      {
        id: 'abc',
        runtime: 'docker',
        name: 'web-api',
        subtitle: 'nginx:1.27 · abc',
        status: 'Up 2 hours',
      },
      {
        id: 'prod/worker-1/app',
        runtime: 'kubernetes',
        name: 'worker-1 (app)',
        subtitle: 'ns/prod',
        status: 'Running',
        namespace: 'prod',
        podName: 'worker-1',
        containerName: 'app',
      },
    ]
    expect(CONTAINER_SHELL_PRESETS).toContain('/bin/sh')
    expect(filterContainerTargets(targets, '')).toHaveLength(2)
    expect(filterContainerTargets(targets, 'nginx')).toHaveLength(1)
    expect(filterContainerTargets(targets, 'prod')).toHaveLength(1)
    expect(filterContainerTargets(targets, 'missing')).toHaveLength(0)
  })
})
