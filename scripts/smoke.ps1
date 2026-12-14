#Requires -Version 7.4
param([switch]$WithMedia)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
function Test-SilahWindowCorners([string]$Path) {
    $image = [Drawing.Bitmap]::new($Path)
    try {
        $right = $image.Width - 1
        $bottom = $image.Height - 1
        # All four corners should share one alpha silhouette, including the
        # modal scrim. Insets are in physical pixels at the native desktop DPI.
        if ($image.GetPixel(0,0).A -gt 4) {throw "Opaque corner in $Path"}
        for ($x = 0; $x -lt 36; $x++) {
            for ($y = 0; $y -lt 36; $y++) {
                $a = [int]$image.GetPixel($x,$y).A
                $b = [int]$image.GetPixel($right-$x,$y).A
                $c = [int]$image.GetPixel($x,$bottom-$y).A
                $d = [int]$image.GetPixel($right-$x,$bottom-$y).A
                if ([Math]::Abs($a-$b) -gt 8 -or [Math]::Abs($a-$c) -gt 8 -or [Math]::Abs($a-$d) -gt 8) {
                    throw "Mismatched corner alpha in $Path at $x, $y"
                }
            }
        }
    } finally { $image.Dispose() }
}
function Test-SilahFooter([string]$Path, [int]$LogicalWidth) {
    $image = [Drawing.Bitmap]::new($Path)
    try {
        # The strip between the last card and the status text is continuous glass.
        # Check across the window so an animated highlight cannot count as a rule.
        $dpi = $image.Width / $LogicalWidth
        for ($d = [int](30*$dpi); $d -le [int](43*$dpi); $d++) {
            $y = $image.Height - $d
            $jumps = 0
            for ($i = 1; $i -le 20; $i++) {
                $x = [int]($image.Width * $i / 21)
                $a = $image.GetPixel($x,$y)
                $b = $image.GetPixel($x,($y-1))
                if ([Math]::Abs([int]$a.R-$b.R) + [Math]::Abs([int]$a.G-$b.G) + [Math]::Abs([int]$a.B-$b.B) -gt 24) {
                    $jumps++
                }
            }
            if ($jumps -ge 16) { throw "Horizontal line above the status area at row $y in $Path" }
        }
    } finally { $image.Dispose() }
}
$run = Join-Path $env:TEMP ("Silah portable test " + [guid]::NewGuid().ToString('N'))
$bundle = Join-Path $run 'package'
$single = Join-Path $run 'executable alone'
$project = Split-Path -Parent $PSScriptRoot
$internal = Join-Path $project 'target/portable'
$zip = Join-Path $internal 'Silah-win-x64.zip'
& "$PSScriptRoot/sensor-check.ps1" -Release $internal
$expectedMsi = (Get-FileHash -LiteralPath (Join-Path $internal 'SilahCpuSensorSetup.msi')).Hash
$previous = $env:SILAH_CAPTURE
try {
    [IO.Compression.ZipFile]::ExtractToDirectory($zip,$bundle)
    if (Compare-Object @('Silah.exe') @(Get-ChildItem $bundle -Name -Force)) {throw 'Unexpected ZIP contents.'}
    $profileDir = (New-Item -Path (Join-Path $run 'Fresh profile') -ItemType Directory).FullName
    $empty = (New-Item -Path (Join-Path $run 'Empty temporary folder') -ItemType Directory).FullName
    $environment = @{LOCALAPPDATA=$profileDir;TEMP=$empty;TMP=$empty;PATH="$env:SystemRoot\System32"}
    [void](New-Item -Path $single -ItemType Directory)
    $source = Join-Path $project 'dist/Silah.exe'
    Copy-Item -LiteralPath $source -Destination $single
    foreach ($folder in $bundle,$single) {
        $exe = Join-Path $folder Silah.exe
        if ((Get-FileHash $exe).Hash -ne (Get-FileHash $source).Hash) {throw 'Executable mismatch.'}
        $name = Split-Path $folder -Leaf
        $log = Join-Path $run "$name.bundle"
        $check = Start-Process -FilePath $exe -WorkingDirectory $run -Environment $environment -ArgumentList '--check-bundle' -PassThru -WindowStyle Hidden -RedirectStandardOutput $log -Wait
        if ($check.ExitCode -or (Get-Content -LiteralPath $log -Raw).Trim() -ne $expectedMsi) {throw 'Bundled installer mismatch.'}
        if (Get-ChildItem -LiteralPath $empty -Filter 'Silah setup *') {throw 'Sensor staging directory was left behind.'}
        $env:SILAH_CAPTURE = (New-Item -ItemType Directory -Path (Join-Path $run "$name captures")).FullName
        $arguments = if ($folder -eq $bundle) {'--demo --small'} else {'--demo'}
        $app = Start-Process -FilePath $exe -WorkingDirectory $run -Environment $environment -ArgumentList $arguments -WindowStyle Hidden -PassThru -RedirectStandardError (Join-Path $run "$name.err")
        if (!$app.WaitForExit(25000)) { $app.Kill(); throw "Preview timed out in $name" }
        if ($app.ExitCode) {throw "Preview exited with $($app.ExitCode)."}
        foreach ($tab in 'Dashboard','Cooling','Lighting','Display','Settings','TakeControl') {
            if ((Get-Item (Join-Path $env:SILAH_CAPTURE "$tab.png")).Length -lt 10240) {
                throw "$tab preview is incomplete."
            }
            Test-SilahWindowCorners (Join-Path $env:SILAH_CAPTURE "$tab.png")
            Test-SilahFooter (Join-Path $env:SILAH_CAPTURE "$tab.png") ($folder -eq $bundle ? 990 : 1240)
        }
        Write-Output "All five pages and the control dialog opened from $name."
    }
    $env:SILAH_CAPTURE = $null
    if ($WithMedia) {
        & "$PSScriptRoot/media-check.ps1" -Executable (Join-Path $single Silah.exe) -Work $run -Environment $environment
    }
    foreach ($folder in $bundle,$single) {
        if (Compare-Object @('Silah.exe') @(Get-ChildItem $folder -Name -Force)) {throw 'Unexpected companion file on disk.'}
    }
    $stdout = Join-Path $run 'probe.txt'
    $probe = Start-Process -FilePath (Join-Path $single Silah.exe) -WorkingDirectory $run -Environment $environment -WindowStyle Hidden -ArgumentList '--probe' -RedirectStandardOutput $stdout -RedirectStandardError (Join-Path $run 'probe.err') -PassThru
    if (!$probe.WaitForExit(12000)) { $probe.Kill(); throw 'Probe timed out.' }
    if ($probe.ExitCode) {throw 'Probe failed.'}
    Get-Content $stdout,(Join-Path $run 'probe.err')
    Write-Output "Screenshots and test output in $run"
} finally { $env:SILAH_CAPTURE = $previous }
