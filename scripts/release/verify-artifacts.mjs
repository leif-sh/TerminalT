import { createHash } from 'node:crypto'
import { readFile, readdir, stat, writeFile } from 'node:fs/promises'
import { basename, join } from 'node:path'
import { execFileSync } from 'node:child_process'

const bundle = new URL('../../src-tauri/target/release/bundle/', import.meta.url).pathname.slice(1)
const output = new URL('../../release-checksums.sha256', import.meta.url).pathname.slice(1)
const manifest = JSON.parse(await readFile(new URL('../../package.json', import.meta.url), 'utf8'))
if (process.env.TERMINALT_RELEASE_TAG && process.env.TERMINALT_RELEASE_TAG !== `v${manifest.version}`) {
  throw new Error(`Release tag ${process.env.TERMINALT_RELEASE_TAG} does not match v${manifest.version}.`)
}
const files = []
await walk(bundle)
const nsisInstallers = files.filter((path) => basename(path).includes(`_${manifest.version}_`) && /\.exe$/.test(path))
if (nsisInstallers.length !== 1) throw new Error(`Expected exactly one NSIS installer for ${manifest.version}, found ${nsisInstallers.length}.`)
const msiInstallers = files.filter((path) => basename(path).includes(`_${manifest.version}_`) && /\.msi$/.test(path))
if (msiInstallers.length !== 1) throw new Error(`Expected exactly one MSI installer for ${manifest.version}, found ${msiInstallers.length}.`)

const nsisPath = nsisInstallers[0]
const msiPath = msiInstallers[0]
const nsisSignature = (await readFile(`${nsisPath}.sig`, 'utf8')).trim()
if (!nsisSignature || nsisSignature.length > 4096) throw new Error('NSIS updater signature is missing or invalid.')
const msiSignature = (await readFile(`${msiPath}.sig`, 'utf8')).trim()
if (!msiSignature || msiSignature.length > 4096) throw new Error('MSI updater signature is missing or invalid.')

const nsisHash = createHash('sha256').update(await readFile(nsisPath)).digest('hex')
const msiHash = createHash('sha256').update(await readFile(msiPath)).digest('hex')
const lines = [
  `${nsisHash}  ${basename(nsisPath)}`,
  `${msiHash}  ${basename(msiPath)}`,
]
await writeFile(output, `${lines.join('\n')}\n`)
const downloadUrl = `https://github.com/leif-sh/TerminalT/releases/download/v${manifest.version}/${encodeURIComponent(basename(nsisPath))}`
const latest = {
  version: manifest.version,
  notes: process.env.TERMINALT_RELEASE_NOTES ?? `TerminalT ${manifest.version} stable update`,
  pub_date: releaseDate(),
  minimumDirectVersion: process.env.TERMINALT_MINIMUM_DIRECT_VERSION ?? '0.1.0-11',
  schemaMigration: process.env.TERMINALT_SCHEMA_MIGRATION === 'true',
  sha256: nsisHash,
  platforms: {
    'windows-x86_64': { signature: nsisSignature, url: downloadUrl },
  },
}
validateLatest(latest, basename(nsisPath))
await writeFile('latest.json', `${JSON.stringify(latest, null, 2)}\n`)
const cliPackage = JSON.parse(await readFile('node_modules/@tauri-apps/cli/package.json', 'utf8'))
const provenance = {
  version: manifest.version,
  commit: process.env.GITHUB_SHA ?? execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
  runner: process.env.RUNNER_OS ?? process.platform,
  node: process.version,
  rustc: execFileSync('rustc', ['--version'], { encoding: 'utf8' }).trim(),
  tauriCli: cliPackage.version,
  artifact: basename(nsisPath),
  sha256: nsisHash,
  signaturePresent: true,
  artifacts: [
    {
      type: 'nsis',
      artifact: basename(nsisPath),
      sha256: nsisHash,
      signaturePresent: true,
    },
    {
      type: 'msi',
      artifact: basename(msiPath),
      sha256: msiHash,
      signaturePresent: true,
    },
  ],
}
await writeFile('release-provenance.json', `${JSON.stringify(provenance, null, 2)}\n`)
console.log(`Verified signed NSIS and MSI updater artifacts and generated latest.json for ${manifest.version}.`)

function validateLatest(latest, artifactName) {
  if (!/^\d+\.\d+\.\d+-\d+$/.test(latest.version) || !/^\d+\.\d+\.\d+-\d+$/.test(latest.minimumDirectVersion)) {
    throw new Error('Manifest versions must match MAJOR.MINOR.PATCH-N.')
  }
  if (!/^[a-f\d]{64}$/.test(latest.sha256)) throw new Error('Manifest SHA-256 is invalid.')
  const platform = latest.platforms['windows-x86_64']
  const url = new URL(platform.url)
  if (url.protocol !== 'https:' || url.hostname !== 'github.com' || !url.pathname.startsWith('/leif-sh/TerminalT/releases/download/')) {
    throw new Error('Updater artifact URL is outside the fixed HTTPS release origin.')
  }
  if (decodeURIComponent(url.pathname.split('/').at(-1)) !== artifactName) throw new Error('Manifest URL does not reference the hashed artifact.')
}

function releaseDate() {
  const epoch = Number(process.env.SOURCE_DATE_EPOCH)
  return Number.isFinite(epoch) && epoch > 0 ? new Date(epoch * 1000).toISOString() : new Date().toISOString()
}
async function walk(path) {
  for (const name of await readdir(path)) {
    const child = join(path, name)
    if ((await stat(child)).isDirectory()) await walk(child)
    else files.push(child)
  }
}
