param([string[]]$Cases)
if ((Get-Location).Path -notmatch '[\\/]target[\\/]update-lab(-[a-f0-9]+)?$') {throw 'Run from an isolated fixture tree.'}
$ErrorActionPreference='Stop'
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class PrivateSilahQA {
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)]
 struct SI {public int cb;public string reserved,desktop,title; public int x,y,w,h,cols,rows,fill,flags;public short show,cb2; public IntPtr reserved2,input,output,err;}
 [StructLayout(LayoutKind.Sequential)] struct PI {public IntPtr process,thread;public int pid,tid;}
 [DllImport("user32.dll",SetLastError=true,CharSet=CharSet.Unicode)] static extern IntPtr CreateDesktopW(string desktop,IntPtr device,IntPtr mode,uint flags,uint access,IntPtr sa);
 [DllImport("user32.dll")] public static extern bool CloseDesktop(IntPtr desktop);
 [DllImport("kernel32.dll",SetLastError=true,CharSet=CharSet.Unicode)] static extern bool CreateProcessW(string app,string cmd,IntPtr ps,IntPtr ts,bool inherit,uint flags,IntPtr env,string cwd,ref SI info,out PI pi);
 [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
 public static IntPtr Launch(string path,string cwd,string name){
   IntPtr desktop=CreateDesktopW(name,IntPtr.Zero,IntPtr.Zero,0,0x1ff,IntPtr.Zero);
   if(desktop==IntPtr.Zero)throw new System.ComponentModel.Win32Exception();
   var info=new SI{cb=Marshal.SizeOf(typeof(SI)),desktop=name,flags=1,show=0};PI pi;
   if(!CreateProcessW(path,"\""+path+"\" --demo --tray-test --read-only --small",IntPtr.Zero,IntPtr.Zero,false,0x08000000,IntPtr.Zero,cwd,ref info,out pi))throw new System.ComponentModel.Win32Exception();
   CloseHandle(pi.process);CloseHandle(pi.thread);return desktop;
 }
}
'@
$expected=@{
  success='0.4.19 healthy'; rollback='previous version was restored'; park='Save or revert'
  failhelper='could not verify the handoff'; tampered='release signature'; incomplete='incomplete'
  offline='silent offline'; current='0.4.18 current'; protected='writable installation folder'; radiator='preview'
}
$run=(New-Item -ItemType Directory -Path ("run-"+[guid]::NewGuid().ToString('N').Substring(0,6))).FullName
Write-Output $run
$save=$env:LOCALAPPDATA
foreach($case in $Cases){
  $folder=(New-Item -ItemType Directory -Path (Join-Path $run $case)).FullName
  $env:SILAH_QA=$folder
  $env:SILAH_CASE=$case
  $env:LOCALAPPDATA=$folder
  $exe=Join-Path $folder 'My Silah.exe'
  Copy-Item -LiteralPath 'v0.4.18/Silah.exe' -Destination $exe
  Copy-Item -LiteralPath 'v0.4.19' -Destination $folder -Recurse
  $tag=if($case -eq 'current'){'v0.4.18'}else{'v0.4.19'}
  $assets=foreach($name in 'Silah.exe','update.json','update.json.sig'){@{name=$name;state='uploaded'}}
  if($case -ne 'offline'){
    @{draft=$false;prerelease=$false;tag_name=$tag;assets=$assets}|ConvertTo-Json -Depth 5 -Compress|Set-Content -LiteralPath (Join-Path $folder 'latest') -Encoding utf8NoBOM
  }
  if($case -eq 'tampered'){[IO.File]::WriteAllBytes("$folder\v0.4.19\update.json.sig",[byte[]]::new(64))}
  if($case -eq 'incomplete'){[IO.File]::WriteAllBytes("$folder\v0.4.19\Silah.exe",[byte[]]::new(1024))}
  if($case -eq 'protected'){(Get-Item -LiteralPath $exe).IsReadOnly=$true}
  $desk=[PrivateSilahQA]::Launch($exe,$folder,"SilahCheck"+[guid]::NewGuid().ToString("N"))
  try{
    for($i=0;$i -lt 250 -and !(Test-Path -LiteralPath "$folder\result");$i++){Start-Sleep -Milliseconds 100}
    Start-Sleep -Milliseconds 450
    $result=Get-Content -LiteralPath "$folder\result" -ErrorAction SilentlyContinue
    $ver=(Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
    $procs=@(Get-Process -Name 'My Silah','install' -ErrorAction SilentlyContinue|Where-Object {$_.Path -and $_.Path.StartsWith($folder)})
    "$case $result binary=$ver remaining=$($procs.Count)"
    $probes=Get-Content -Path "$folder\process-*"
    $hosts=@($probes|Where-Object {$_ -notmatch '--panel'})
    $expectedHosts=switch($case){success {2} rollback {3} default {1}}
    $expectedVersion=if($case -eq 'success'){'0.4.19'}else{'0.4.18'}
    if(!$result -or !$result.Contains($expected[$case]) -or $ver -ne $expectedVersion -or $procs.Count -ne 0 -or
      $hosts.Count -ne $expectedHosts -or ($hosts -notmatch '--read-only') -or
      ($case -eq 'park' -and @($probes -match '--panel').Count -ne 2)) {
        throw "Unexpected outcome in $folder"
    }
    if((Get-FileHash -LiteralPath $exe).Hash -ne (Get-FileHash -LiteralPath "v$expectedVersion/Silah.exe").Hash) {
        throw "Installed bytes differ from the signed package in $folder"
    }
  } finally {
    [void][PrivateSilahQA]::CloseDesktop($desk)
    $env:LOCALAPPDATA=$save
    $env:SILAH_CASE=$null
    $env:SILAH_QA=$null
  }
}
