#Requires -Version 7.0
# Inspect the actual release payloads without invoking Windows Installer actions.
param([string]$Release)
$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
$service = Get-Item -LiteralPath (Join-Path $project 'target/release/SilahCpuSensor.exe')
if (!$Release) { $Release = Join-Path $project 'target/portable' }
if (!('SilahInstallerCheck' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class SilahInstallerCheck {
    [DllImport("msi.dll")] static extern uint MsiCloseHandle(uint h);
    [DllImport("msi.dll", CharSet=CharSet.Unicode)] static extern uint MsiVerifyPackageW(string path);
    [DllImport("msi.dll", CharSet=CharSet.Unicode)] static extern uint MsiOpenDatabaseW(string path, IntPtr mode, out uint db);
    [DllImport("msi.dll", CharSet=CharSet.Unicode)] static extern uint MsiDatabaseOpenViewW(uint db, string query, out uint view);
    [DllImport("msi.dll")] static extern uint MsiViewExecute(uint view, uint args);
    [DllImport("msi.dll")] static extern uint MsiViewFetch(uint view, out uint record);
    [DllImport("msi.dll")] static extern uint MsiRecordDataSize(uint record, uint field);
    [DllImport("msi.dll")] static extern uint MsiRecordReadStream(uint record, uint field, [Out] byte[] data, ref uint count);
    static void Check(uint result) {
        if (result != 0) throw new Win32Exception((int)result);
    }
    public static byte[] Read(string path, string query, bool stream, bool expectEmpty = false) {
        uint db=0, view=0, record=0;
        try {
            Check(MsiVerifyPackageW(path));
            Check(MsiOpenDatabaseW(path, IntPtr.Zero, out db));
            Check(MsiDatabaseOpenViewW(db, query, out view));
            Check(MsiViewExecute(view, 0));
            uint result = MsiViewFetch(view, out record);
            if (expectEmpty) {
                if (result == 0) throw new Exception("Expected an empty result for " + query);
                if (result != 259) Check(result); // ERROR_NO_MORE_ITEMS
                return null;
            }
            Check(result);
            if (!stream) return null;
            uint size=MsiRecordDataSize(record, 1);
            var bytes=new byte[size];
            Check(MsiRecordReadStream(record, 1, bytes, ref size));
            if (size == 0 || size != bytes.Length) throw new Exception("Incomplete stream");
            return bytes;
        } finally {
            if (record != 0) MsiCloseHandle(record);
            if (view != 0) MsiCloseHandle(view);
            if (db != 0) MsiCloseHandle(db);
        }
    }
}
'@
}
$name = 'SilahCpuSensorSetup.msi'
$path = (Get-Item -LiteralPath (Join-Path $Release $name)).FullName
[SilahInstallerCheck]::Read($path, 'SELECT * FROM `ServiceInstall` WHERE `Name`=''SilahCpuSensor'' AND `Component_`=''Sensor'' AND `StartType`=2',$false)
[SilahInstallerCheck]::Read($path, 'SELECT * FROM `ServiceControl` WHERE `Name`=''SilahCpuSensor'' AND `Event`=163',$false)
# AppSearch must find the table, but a PawnDriver file signature would
# change the 64-bit ImagePath lookup from a registry search to a file search.
[SilahInstallerCheck]::Read($path, 'SELECT * FROM `AppSearch` WHERE `Property`=''PAWNIOPRESENT'' AND `Signature_`=''PawnDriver''',$false)
[SilahInstallerCheck]::Read($path, 'SELECT * FROM `RegLocator` WHERE `Signature_`=''PawnDriver'' AND `Root`=2 AND `Key`=''SYSTEM\CurrentControlSet\Services\PawnIO'' AND `Name`=''ImagePath'' AND `Type`=18',$false)
[SilahInstallerCheck]::Read($path, 'SELECT `FileName`, `MinVersion`, `MaxVersion`, `MinSize`, `MaxSize`, `MinDate`, `MaxDate`, `Languages` FROM `Signature` WHERE `Signature`=''PawnDriver''',$false,$true)
$work = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP ('Silah verify '+[guid]::NewGuid().ToString('N')))).FullName
$cab = Join-Path $work 'sensor.cab'
$payload = Join-Path $work 'SilahCpuSensor.exe'
try {
    $bytes = [SilahInstallerCheck]::Read($path, 'SELECT `Data` FROM `_Streams` WHERE `Name`=''sensor.cab''',$true)
    [IO.File]::WriteAllBytes($cab, $bytes)
    $contents = & "$env:SystemRoot\System32\expand.exe" -D $cab
    if (!($contents -cmatch 'SilahCpuSensor\.exe\s*$')) { throw 'Cabinet missing service file key.' }
    & "$env:SystemRoot\System32\expand.exe" $cab $payload | Out-Null
    if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $payload).Hash -ne (Get-FileHash -LiteralPath $service.FullName).Hash) {
        throw "Service payload mismatch in $name"
    }

    $driver = [SilahInstallerCheck]::Read($path, 'SELECT `Data` FROM `Binary` WHERE `Name`=''SignedPawnInstaller''',$true)
    if ([Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($driver)) -ne '1F519A22E47187F70A1379A48CA604981C4FCF694F4E65B734AAA74A9FBA3032') {
        throw 'Driver package mismatch.'
    }
    Write-Output "Verified $name driver lookup, service tables and embedded payloads."
} finally {
    foreach ($item in $cab,$payload,$work) {
        if (Test-Path -LiteralPath $item) {Remove-Item -LiteralPath $item}
    }
}
