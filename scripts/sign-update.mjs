// Sign the final packaged executable. The key is only supplied to this step.
import { createHash, createPrivateKey, createPublicKey, sign, verify } from 'node:crypto'
import { readFileSync, writeFileSync } from 'node:fs'

const tag = process.argv[2]
if (!/^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(tag)) throw Error('Expected vX.Y.Z')
if (!process.env.SILAH_UPDATE_KEY) throw Error('Configure SILAH_UPDATE_KEY before publishing. See docs/updates.md.')
const key = createPrivateKey({key: Buffer.from(process.env.SILAH_UPDATE_KEY, 'base64'), type: 'pkcs8', format: 'der'})
const pub = createPublicKey(key)
if (key.asymmetricKeyType !== 'ed25519' || !pub.export({format:'der',type:'spki'}).subarray(-32).equals(readFileSync('assets/update.pub'))) {
  throw Error('Signing key does not match the pinned Ed25519 public key.')
}
const exe = readFileSync('dist/Silah.exe')
const manifest = Buffer.from(JSON.stringify({
  app:'oshoubber/Silah', version:tag.slice(1), target:'x86_64-pc-windows-msvc',
  distribution:'portable', asset:'Silah.exe', size:exe.length,
  sha256:createHash('sha256').update(exe).digest('hex')
}))
const signature = sign(null, manifest, key)
if (!verify(null, manifest, pub, signature)) throw Error('Invalid update signature')
writeFileSync('target/portable/update.json', manifest)
writeFileSync('target/portable/update.json.sig', signature)
