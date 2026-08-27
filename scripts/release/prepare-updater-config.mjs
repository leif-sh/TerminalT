import { writeFile } from 'node:fs/promises'

const publicKey = process.env.TAURI_UPDATER_PUBLIC_KEY?.trim()
const privateKey = process.env.TAURI_SIGNING_PRIVATE_KEY?.trim()

if (!publicKey || !/^untrusted comment:[^\r\n]+\r?\n[\w+/=]{40,}$/i.test(publicKey)) {
  throw new Error('TAURI_UPDATER_PUBLIC_KEY must contain the reviewed Tauri minisign public key, not a file path.')
}
if (!privateKey) {
  throw new Error('TAURI_SIGNING_PRIVATE_KEY is required for updater artifacts and must come from a protected CI secret or offline signing environment.')
}

const config = {
  bundle: {
    createUpdaterArtifacts: true,
  },
  plugins: {
    updater: {
      pubkey: publicKey,
    },
  },
}

await writeFile('src-tauri/tauri.release.conf.json', `${JSON.stringify(config, null, 2)}\n`, { mode: 0o600 })
console.log('Prepared release-only updater configuration with the reviewed public key.')
