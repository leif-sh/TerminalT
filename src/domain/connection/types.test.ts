import { describe, expect, it } from 'vitest'
import {
  buildGroupTree,
  draftFromProfile,
  filterConnections,
  flattenGroupOptions,
  getDescendantGroupIds,
  initialConnectionDraft,
  parseQuickTarget,
  toConnectionRequest,
  toReconnectDraft,
  toSaveConnectionRequest,
  validateConnectionDraft,
} from './types'

describe('connection form', () => {
  it('removes temporary secrets from reconnect state', () => {
    const reconnect = toReconnectDraft({
      ...initialConnectionDraft,
      name: 'server',
      host: 'example.com',
      username: 'user',
      password: 'temporary-password',
      privateKeyPassphrase: 'temporary-passphrase',
    })

    expect(reconnect.password).toBe('')
    expect(reconnect.privateKeyPassphrase).toBe('')
  })

  it('requires a host, username, and password', () => {
    expect(validateConnectionDraft(initialConnectionDraft)).toMatchObject({
      name: expect.any(String),
      host: expect.any(String),
      username: expect.any(String),
      password: expect.any(String),
    })
  })

  it('rejects unsafe numeric boundaries', () => {
    const draft = {
      ...initialConnectionDraft,
      host: 'server.example',
      port: 65_536,
      username: 'alice',
      password: 'secret',
      timeoutSeconds: 4,
    }

    expect(validateConnectionDraft(draft)).toMatchObject({
      port: expect.any(String),
      timeoutSeconds: expect.any(String),
    })
  })

  it('normalizes whitespace and derives an unnamed connection label', () => {
    const request = toConnectionRequest({
      ...initialConnectionDraft,
      host: '  server.example  ',
      username: '  alice  ',
      password: 'secret',
    })

    expect(request).toMatchObject({
      name: 'server.example',
      host: 'server.example',
      username: 'alice',
      columns: 80,
      rows: 24,
    })
  })

  it('requires a key path for private-key authentication', () => {
    expect(validateConnectionDraft({
      ...initialConnectionDraft,
      host: 'server.example',
      username: 'alice',
      authType: 'privateKey',
    })).toMatchObject({ privateKeyPath: expect.any(String) })
  })

  it.each(['keyboardInteractive', 'agent'] as const)('does not require a persisted secret for %s authentication', (authType) => {
    const draft = {
      ...initialConnectionDraft,
      name: 'server',
      host: 'server.example',
      username: 'alice',
      authType,
      rememberCredential: true,
    }
    expect(validateConnectionDraft(draft)).toEqual({})
    expect(toSaveConnectionRequest(draft)).toMatchObject({
      authType,
      rememberCredential: false,
      secret: undefined,
      privateKeyPath: undefined,
    })
  })

  it('parses quick targets including bracketed IPv6', () => {
    expect(parseQuickTarget('alice@server.example:2200')).toEqual({ username: 'alice', host: 'server.example', port: 2200 })
    expect(parseQuickTarget('root@[2001:db8::1]:2222')).toEqual({ username: 'root', host: '2001:db8::1', port: 2222 })
    expect(() => parseQuickTarget('root@2001:db8::1')).toThrow('方括号')
  })


  it('searches name, host, username, and note without case sensitivity', () => {
    const profile = {
      id: 'one', name: 'Production', host: 'api.example', port: 22, username: 'Deploy',
      authType: 'password' as const, groupId: 'default', note: 'Primary database', timeoutSeconds: 15,
      createdAt: '', updatedAt: '',
    }
    expect(filterConnections([profile], ' production ')).toHaveLength(1)
    expect(filterConnections([profile], 'EXAMPLE')).toHaveLength(1)
    expect(filterConnections([profile], 'deploy')).toHaveLength(1)
    expect(filterConnections([profile], 'database')).toHaveLength(1)
    expect(filterConnections([profile], 'missing')).toHaveLength(0)
  })

  it('preserves environmentTag across draft and save request mapping', () => {
    const draft = { ...initialConnectionDraft, host: 'prod.example', username: 'ops', password: 'secret', environmentTag: 'prod' as const }
    expect(toSaveConnectionRequest(draft).environmentTag).toBe('prod')
    expect(draftFromProfile({
      id: '1', name: 'Prod', host: 'prod.example', port: 22, username: 'ops',
      authType: 'password', groupId: 'default', timeoutSeconds: 15, environmentTag: 'staging',
      createdAt: '', updatedAt: '',
    }).environmentTag).toBe('staging')
  })

  it('builds group trees safely, detects descendants, and flattens labels', () => {
    const groups = [
      { id: 'default', name: '默认分组', createdAt: '', updatedAt: '' },
      { id: 'prod', name: '生产', createdAt: '', updatedAt: '' },
      { id: 'web', name: 'Web', parentGroupId: 'prod', createdAt: '', updatedAt: '' },
      { id: 'edge', name: 'Edge', parentGroupId: 'web', createdAt: '', updatedAt: '' },
      // cycle guard check
      { id: 'cyc-a', name: 'CycleA', parentGroupId: 'cyc-b', createdAt: '', updatedAt: '' },
      { id: 'cyc-b', name: 'CycleB', parentGroupId: 'cyc-a', createdAt: '', updatedAt: '' },
    ]
    const tree = buildGroupTree(groups)
    expect(tree.find((node) => node.group.id === 'prod')?.children[0]?.children[0]?.group.id).toBe('edge')
    expect([...getDescendantGroupIds(groups, 'prod')]).toEqual(['prod', 'web', 'edge'])
    const options = flattenGroupOptions(groups, 'web')
    expect(options.map((item) => item.label)).toContain('生产')
    expect(options.map((item) => item.id)).not.toContain('web')
    expect(options.map((item) => item.id)).not.toContain('edge')
  })

  it('skips per-connection credential requirements when linked to an identity template and validates advanced SSH options', () => {
    const linked = {
      ...initialConnectionDraft,
      name: 'App',
      host: 'app.example',
      identityId: 'id-1',
      forwardAgent: true,
      startupCommand: 'cd /srv/app',
      termType: 'xterm-256color',
      sendEnv: [{ name: 'LANG', value: 'zh_CN.UTF-8' }],
      encoding: 'gb18030' as const,
      compression: true,
      algorithmPolicy: 'compatible' as const,
    }
    expect(validateConnectionDraft(linked)).toEqual({})
    const saveReq = toSaveConnectionRequest(linked)
    expect(saveReq.identityId).toBe('id-1')
    expect(saveReq.rememberCredential).toBe(false)
    expect(saveReq.forwardAgent).toBe(true)
    expect(saveReq.encoding).toBe('gb18030')

    const badTerm = { ...linked, termType: 'bad;term' }
    expect(validateConnectionDraft(badTerm).termType).toBeTruthy()
    const badEnv = { ...linked, sendEnv: [{ name: '1BAD', value: 'x' }] }
    expect(validateConnectionDraft(badEnv).sendEnv).toBeTruthy()
  })

  it('filters connections by tags and favorites', () => {
    const profiles = [
      {
        id: '1', name: 'A', host: 'a.example', port: 22, username: 'ops',
        authType: 'password' as const, groupId: 'default', timeoutSeconds: 15,
        tags: ['k8s', 'prod-cn'], favorite: true, createdAt: '', updatedAt: '',
      },
      {
        id: '2', name: 'B', host: 'b.example', port: 22, username: 'ops',
        authType: 'password' as const, groupId: 'default', timeoutSeconds: 15,
        tags: ['db'], favorite: false, createdAt: '', updatedAt: '',
      },
    ]
    expect(filterConnections(profiles, '#k8s')).toHaveLength(1)
    expect(filterConnections(profiles, 'fav')).toHaveLength(1)
    expect(filterConnections(profiles, 'prod-cn')).toHaveLength(1)
  })
})
