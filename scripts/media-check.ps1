#Requires -Version 7.4
# The test runner alone invokes FFmpeg, to create fixtures and independently
# decode the stream produced by the isolated, packaged Windows application.
param([Parameter(Mandatory)][string]$Executable, [Parameter(Mandatory)][string]$Work, [Parameter(Mandatory)][hashtable]$Environment)
$ErrorActionPreference = 'Stop'
$ff = (Get-Item "$PSScriptRoot/../third_party/FFmpeg/ffmpeg.exe").FullName
if ((Get-FileHash $ff).Hash -ne '59007E8C6BD78034DCD7F8D75459E241F75B3D6240CBE26004CFDBA9C8C5B262') {throw 'Unexpected test decoder'}
$video = Join-Path $Work 'Test front clip.mp4'
$gif = Join-Path $Work 'Test side animation.gif'
& $ff -nostdin -loglevel error -y -f lavfi -i 'color=blue:s=320x180:r=30:d=0.3' -filter:v 'drawbox=y=0:w=iw:h=ih/2:color=green:t=fill' -c:v libx264 -an $video
if ($LASTEXITCODE) {throw 'Could not create video fixture'}
& $ff -nostdin -loglevel error -y -f lavfi -i 'color=red:s=160x160:r=10:d=0.6' -filter:v "drawbox=w=iw:h=ih:color=white:t=fill:enable='gte(t,0.3)'" -an $gif
if ($LASTEXITCODE) {throw 'Could not create GIF fixture'}
$log = Join-Path $Work 'native.out'
$err = Join-Path $Work 'native.err'
function Invoke-SilahMediaProbe {
    $arguments = '--probe-media "{0}" "{1}"' -f $video,$gif
    $probe = Start-Process -FilePath $Executable -WorkingDirectory $Work -Environment $Environment -WindowStyle Hidden -ArgumentList $arguments -PassThru -RedirectStandardOutput $log -RedirectStandardError $err
    if (!$probe.WaitForExit(30000)) { $probe.Kill(); throw 'Media test timed out.' }
    if ($probe.ExitCode) {throw "Video probe failed. $(Get-Content -Raw $err)"}
}
Invoke-SilahMediaProbe
$files = @(Get-ChildItem -Path (Join-Path $Environment.LOCALAPPDATA 'Silah/rust-cache') -Filter '*.h264')
if ($files.Count -ne 1) { throw 'Expected one native video cache file.' }
$movie = $files[0]
$mtime = $movie.LastWriteTimeUtc
Invoke-SilahMediaProbe
$movie.Refresh()
if ($mtime -ne $movie.LastWriteTimeUtc) {throw 'Warm cache was rewritten.'}
# Scale all frames to a sample grid and check both regions before and after
# the short MP4 wraps. The source's upper half must rotate to the right.
$rgb = Join-Path $Work 'frames.rgb'
& $ff -nostdin -loglevel error -xerror -y -i $movie.FullName -vf 'scale=108:228' -fps_mode passthrough -pix_fmt rgb24 -f rawvideo $rgb
if ($LASTEXITCODE) {throw 'The independent decoder rejected the stream.'}
$data = [IO.File]::ReadAllBytes($rgb)
if ($data.Length -ne 36*108*228*3) {throw "Expected 36 frames, got $($data.Length/(108*228*3))"}
function Get-VideoPixel([int]$Frame,[int]$X,[int]$Y) {
    $i = (($Frame*228+$Y)*108+$X)*3
    $data[$i..($i+2)]
}
foreach ($frame in 0,10,22,34) {
    $blue = Get-VideoPixel $frame 20 70
    $green = Get-VideoPixel $frame 86 70
    $side = Get-VideoPixel $frame 54 192
    if ($blue[2] -lt 185 -or $green[1] -lt 85 -or $side[0] -lt 190) {throw "Unexpected region or rotation at frame $frame."}
    if (($frame -lt 18 -and $side[2] -gt 70) -or ($frame -ge 18 -and $side[2] -lt 180)) {throw "Incorrect GIF timing at frame $frame."}
}
"Verified 36 frames, rotation, GIF timing, MP4 looping and cache reuse."
