// One-time bootstrap, before the first updater-enabled release only.
import { generateKeyPairSync } from 'node:crypto'
import { spawnSync } from 'node:child_process'
import { writeFileSync } from 'node:fs'
const repo = 'oshoubber/Silah'
function gh(args,input) {
  const r = spawnSync('gh', ['secret',...args,'--repo',repo], {input,encoding:'utf8',windowsHide:true})
  if (r.error || r.status !== 0) throw Error(r.error?.message ?? r.stderr)
  return r.stdout
}
if (JSON.parse(gh(['list','--json','name'])).some(k=>k.name==='SILAH_UPDATE_KEY')) {
  throw Error('Signing secret already exists. Do not replace a deployed key.')
}
const {privateKey,publicKey}=generateKeyPairSync('ed25519')
const pin=publicKey.export({format:'der',type:'spki'}).subarray(-32)
gh(['set','SILAH_UPDATE_KEY'],privateKey.export({format:'der',type:'pkcs8'}).toString('base64'))
writeFileSync('assets/update.pub',pin)
console.log('Configured the Actions secret. Commit assets/update.pub before releasing.')
