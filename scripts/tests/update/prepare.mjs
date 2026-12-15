import fs from 'node:fs'
import crypto from 'node:crypto'
const root='../..'
if(!/[\\/]target[\\/]update-lab-[a-f0-9]+$/.test(process.cwd())) throw Error('test checkout only')
const version=process.argv[2]
for(const name of ['src','scripts'])fs.cpSync(root+'/'+name,name,{recursive:true})
for (const name of ['Cargo.toml', 'Cargo.lock']) {
  const source = fs.readFileSync(root+'/'+name, 'utf8').replaceAll('\r\n','\n')
  fs.writeFileSync(name, source.replace(/name = "silah"\nversion = "[^"]+"/, 'name = "silah"\nversion = "'+version+'"'))
}
if(!fs.existsSync('fixture-key')){
  let k=crypto.generateKeyPairSync('ed25519')
  fs.writeFileSync('fixture-key',k.privateKey.export({type:'pkcs8',format:'der'}).toString('base64'))
  fs.writeFileSync('assets/update.pub',k.publicKey.export({type:'spki',format:'der'}).subarray(-32))
}
const transform=(path,a,b)=>{
 let s=fs.readFileSync(path,'utf8').replaceAll('\r\n','\n')
 if(!s.includes(a))throw Error('missing '+a)
 fs.writeFileSync(path,s.replace(a,b))
}
// Enable the worker only after replacing the HTTP client with a local reader.
fs.copyFileSync('net-fixture.rs','src/updater/net.rs')
transform('src/updater.rs','if demo {','if false {')
transform('src/updater.rs','_ if demo => worker.phase','_ if false => worker.phase')
transform('src/updater/handoff.rs','show(Phase::Verifying);','show(Phase::Verifying);thread::sleep(Duration::from_millis(400));')
transform('src/updater/handoff.rs','println!("ready");','if std::env::var("SILAH_CASE").as_deref()==Ok("failhelper"){std::process::exit(74)} println!("ready");')
transform('src/app.rs','if self.panel && !self.updater.ready {','self.fixture(&ctx);if self.panel && !self.updater.ready {')
fs.appendFileSync('src/app/updates.rs',fs.readFileSync('driver.rs'))
transform('src/main.rs','let demo = args.iter()',`
    assert!(args.iter().any(|a|a=="--demo"));
    let root=std::path::PathBuf::from(std::env::var_os("SILAH_QA").unwrap());
    std::fs::write(root.join(format!("process-{}",std::process::id())),format!("{} {:?}",env!("CARGO_PKG_VERSION"),args)).unwrap();
    if args.iter().any(|a|a=="--update-start"){
        if std::env::var("SILAH_CASE").as_deref()==Ok("rollback"){std::process::exit(76)}
        std::fs::write(root.join("restarted"),"").unwrap();
    }
    let demo = args.iter()`)
transform('src/platform.rs','let owner = TrayOwner(hwnd);', 'let owner = TrayOwner(hwnd); if demo {PostMessageW(hwnd,OPEN,0,0);}')
console.log('Instrumented demo',version)
