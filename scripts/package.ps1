#Requires -Version 7.0
param([switch]$StageOnly)
$ErrorActionPreference = 'Stop'
$prior = $env:SILAH_SENSOR_MSI
Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    $env:SILAH_SENSOR_MSI = $null
    & "$PSScriptRoot/notices.ps1"
    if (Select-String -Quiet -Path assets/notices.txt -Pattern '^Gaps in cached package notices') {
        throw 'Review the missing license texts before packaging.'
    }
    cargo build --release --bin SilahCpuSensor --locked --offline
    if ($LASTEXITCODE) {throw 'CPU sensor build failed.'}
    $version = (Get-Item target/release/SilahCpuSensor.exe).VersionInfo.ProductVersion
    $internal = (New-Item -ItemType Directory -Force -Path "target/portable").FullName
    & "$PSScriptRoot/sensor-package.ps1" -Destination $internal
    & "$PSScriptRoot/sensor-check.ps1" -Release $internal
    $env:SILAH_SENSOR_MSI = Join-Path $internal 'SilahCpuSensorSetup.msi'
    cargo build --release --bin Silah --locked --offline
    if ($LASTEXITCODE) {throw 'Portable app build failed.'}
    $exe = Get-Item target/release/Silah.exe
    if ($exe.VersionInfo.ProductVersion -ne $version) {throw 'Package version mismatch.'}
    $expected = (Get-FileHash -LiteralPath $env:SILAH_SENSOR_MSI).Hash
    $output = Join-Path $internal 'check.txt'
    $check = Start-Process -FilePath $exe.FullName -ArgumentList '--check-bundle' -WindowStyle Hidden -RedirectStandardOutput $output -PassThru -Wait
    if ($check.ExitCode -or (Get-Content -LiteralPath $output -Raw).Trim() -ne $expected) {throw 'Embedded setup mismatch.'}
    # Keep only one launch path. Keep the archive and verification data with build outputs.
    $dist = (New-Item -ItemType Directory -Force -Path 'dist').FullName
    $local = Join-Path $dist 'Silah.exe'
    $staged = Join-Path $internal 'Silah.exe'
    Copy-Item -LiteralPath $exe.FullName -Destination $staged -Force
    if ((Get-FileHash -LiteralPath $staged).Hash -ne (Get-FileHash -LiteralPath $exe.FullName).Hash) {
        throw "Copy verification failed for $local"
    }
    $zip = Join-Path $internal 'Silah-win-x64.zip'
    $archive = [IO.Compression.ZipFile]::Open($zip + '.tmp', [IO.Compression.ZipArchiveMode]::Create)
    try {
        [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive,$staged,'Silah.exe',[IO.Compression.CompressionLevel]::SmallestSize)
    } finally { $archive.Dispose() }
    [IO.File]::Move($zip + '.tmp', $zip, $true)
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        if ($archive.Entries.Count -ne 1 -or $archive.Entries[0].FullName -cne 'Silah.exe') {
            throw 'The portable ZIP must contain only Silah.exe.'
        }
        $stream = $archive.Entries[0].Open()
        try { $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream)) }
        finally { $stream.Dispose() }
        if ($hash -ne (Get-FileHash -LiteralPath $staged).Hash) { throw 'ZIP verification failed.' }
    } finally { $archive.Dispose() }
    Get-FileHash -LiteralPath $staged,$zip | ForEach-Object {
        "$($_.Hash)  $(Split-Path -Leaf $_.Path)"
    } | Set-Content -LiteralPath (Join-Path $internal 'SHA256SUMS.txt') -Encoding ascii
    if ($StageOnly) {
        Get-Item -LiteralPath $staged,$zip | Select-Object FullName,Length
        return
    }
    # Never replace a running controller's editor or GPU child.
    if (Get-Process -Name Silah -ErrorAction SilentlyContinue | Where-Object Path -eq $local) {
        throw "Exit Silah from Settings before updating $local."
    }
    [IO.File]::Move($staged, $local, $true)
    Write-Output "Updated $local to $version."
    Get-Item -LiteralPath $local,$zip | Select-Object FullName,Length
} finally {
    $env:SILAH_SENSOR_MSI = $prior
    Pop-Location
}
