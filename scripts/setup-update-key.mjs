// One-time bootstrap, before the first updater-enabled release only.
import { generateKeyPairSync } from 'node:crypto'
import { spawnSync } from 'node:child_process'
import { readFileSync, renameSync, writeFileSync } from 'node:fs'
const repo = 'oshoubber/Silah'
const pinPath = new URL('../assets/update.pub', import.meta.url)
const pending = new URL('../assets/update.pub.pending', import.meta.url)
// Only the original, unshipped development pin may be replaced automatically.
if (readFileSync(pinPath).toString('hex') !== '8fe13b39ce7d2f7799caca2bc35a4a9b5ffdbb1cd2bef258f9995e70e254d5c1') {
  throw Error('A release key is already pinned. Preserve it and check the existing signing setup.')
}
function gh(args,input) {
  const r = spawnSync('gh', ['secret',...args,'--repo',repo], {input,encoding:'utf8',windowsHide:true})
  if (r.error || r.status !== 0) throw Error(r.error?.message ?? r.stderr)
  return r.stdout
}
function configured() {
  return JSON.parse(gh(['list','--json','name'])).some(k=>k.name==='SILAH_UPDATE_KEY')
}
if (configured()) {
  throw Error('Signing secret already exists. Do not replace a deployed key.')
}
const {privateKey,publicKey}=generateKeyPairSync('ed25519')
const pin=publicKey.export({format:'der',type:'spki'}).subarray(-32)
// Retain the public half if the network drops after GitHub accepts the secret.
writeFileSync(pending,pin,{flag:'wx'})
gh(['set','SILAH_UPDATE_KEY'],privateKey.export({format:'der',type:'pkcs8'}).toString('base64'))
if (!configured()) throw Error('Could not confirm the signing secret. Check GitHub before retrying.')
renameSync(pending,pinPath)
console.log('Configured the Actions secret. Commit assets/update.pub before releasing.')
