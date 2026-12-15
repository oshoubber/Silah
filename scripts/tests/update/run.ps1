#Requires -Version 7.4
# Build disposable versions and run them on a desktop that is never switched to.
param([string[]]$Cases=@('success','rollback','park','failhelper','tampered','incomplete','offline','current','protected','radiator'))
$ErrorActionPreference='Stop'
if ($env:SILAH_UPDATE_KEY -or $env:SILAH_CAPTURE -or $env:CARGO_TARGET_DIR) {
    throw 'Run from a clean development shell without a signing key or output overrides.'
}
$project=(Resolve-Path "$PSScriptRoot/../../..").Path
$lab=New-Item -ItemType Directory -Path "$project/target/update-lab-$([guid]::NewGuid().ToString('N'))"
foreach ($item in 'build.rs','LICENSE','.cargo','assets','third_party'){
    Copy-Item -LiteralPath (Join-Path $project $item) -Recurse -Destination $lab.FullName
}
Copy-Item -LiteralPath "$PSScriptRoot/prepare.mjs","$PSScriptRoot/driver.rs","$PSScriptRoot/net-fixture.rs" -Destination $lab.FullName
Push-Location $lab.FullName
try {
    foreach ($version in '0.4.18','0.4.19'){
        node prepare.mjs $version
        if ($LASTEXITCODE) {throw 'fixture instrumentation failed'}
        ./scripts/package.ps1
        if ((Get-Item dist/Silah.exe).VersionInfo.ProductVersion -ne $version){throw 'version failed'}
        $dest=New-Item -ItemType Directory -Path "v$version" -Force
        Copy-Item dist/Silah.exe -Destination $dest.FullName
        $env:SILAH_UPDATE_KEY=Get-Content -Raw fixture-key
        try { node scripts/sign-update.mjs "v$version" } finally { $env:SILAH_UPDATE_KEY=$null }
        if ($LASTEXITCODE) {throw 'sign failed'}
        Copy-Item target/portable/update.json* -Destination $dest.FullName
    }
    & "$PSScriptRoot/verify.ps1" -Cases $Cases
} finally {
    if (Test-Path -LiteralPath "$($lab.FullName)/fixture-key"){
        Remove-Item -LiteralPath "$($lab.FullName)/fixture-key"
    }
    Pop-Location
}
