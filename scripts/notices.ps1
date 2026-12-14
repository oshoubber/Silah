#Requires -Version 7.0

$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-msvc'
$project = Split-Path -Parent $PSScriptRoot
$manifest = Join-Path $project 'Cargo.toml'
$lockfile = Join-Path $project 'Cargo.lock'
$assets = Join-Path $project 'assets'
$lockHash = (Get-FileHash -LiteralPath $lockfile -Algorithm SHA256).Hash

function Get-CargoPackages([string] $edges) {
    $packages = cargo tree --manifest-path $manifest --offline --locked --target $target `
        --edges $edges --prefix none --format '{p}'
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo could not read the locked $edges dependency graph."
    }

    foreach ($package in $packages) {
        if ($package -notmatch '^([\w-]+) v(\S+)') {
            throw "Unexpected package in Cargo output: $package"
        }
        "$($Matches[1]) v$($Matches[2])"
    }
}

$runtime = @(Get-CargoPackages 'normal' | Sort-Object -Unique)
$all = @(Get-CargoPackages 'normal,build' | Sort-Object -Unique)
$cargoJson = cargo metadata --manifest-path $manifest --offline --locked `
    --format-version 1 --filter-platform $target
if ($LASTEXITCODE -ne 0) {
    throw 'Cargo could not read cached package metadata.'
}
$metadata = ($cargoJson -join "`n") | ConvertFrom-Json
$packages = @{}
foreach ($package in $metadata.packages) {
    $packages["$($package.name) v$($package.version)"] = $package
}

$texts = [Collections.Generic.List[object]]::new()
$textNumbers = [Collections.Generic.Dictionary[string, int]]::new([StringComparer]::Ordinal)
$gaps = [Collections.Generic.List[string]]::new()
$upstream = Get-Content -LiteralPath (Join-Path $assets 'notices-upstream.json') -Raw | ConvertFrom-Json
foreach ($notice in $upstream) {
    $bytes = [Text.Encoding]::UTF8.GetBytes($notice.Text)
    $digest = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))
    if ($digest -cne $notice.SHA256) {
        throw "Vendored upstream notice does not match its recorded digest: $($notice.Source)"
    }
}

function Add-Notice([string] $source, [string] $body, [string] $upstreamSource) {
    $body = $body.Replace("`r`n", "`n").TrimEnd()
    $key = ($body -replace '\s+', ' ').Trim()
    if (-not $key) {
        throw "Empty notice: $source"
    }
    if (-not $textNumbers.ContainsKey($key)) {
        $texts.Add(@{ Source = $source; Body = $body; Upstream = [Collections.Generic.List[string]]::new() })
        $textNumbers.Add($key, $texts.Count)
    }
    $number = $textNumbers[$key]
    $links = $texts[$number - 1].Upstream
    if ($upstreamSource -and -not $links.Contains($upstreamSource)) {
        $links.Add($upstreamSource)
    }
    $number
}

$inventory = [Collections.Generic.List[string]]::new()

foreach ($label in $all) {
    $package = $packages[$label]
    if (-not $package) {
        throw "Cargo did not return metadata for $label."
    }
    if ($package.id -in $metadata.workspace_members) {
        continue
    }

    $root = Split-Path -Parent $package.manifest_path
    $declaredLicense = $package.license
    if (-not $declaredLicense) { $declaredLicense = 'See supplied license file' }
    $references = [Collections.Generic.List[int]]::new()
    $files = @(Get-ChildItem -LiteralPath $root -File -Recurse | Where-Object {
        $relative = [IO.Path]::GetRelativePath($root, $_.FullName)
        $relative -notmatch '^(tests?|benches|examples|docs)[/\\]' -and
            ($_.Name -match '(^licen[cs]e|^notice|^copying|^copyright|^unlicense|^ofl\.|[-_]license\.)' -or
             ($package.name -eq 'epaint_default_fonts' -and $_.Name -in 'UFL.txt', 'Hack-Regular.txt'))
    } | ForEach-Object { $_.FullName })
    $hasPackageTerms = $false
    if ($package.license_file) {
        $licenseFile = Join-Path $root $package.license_file
        if (Test-Path -LiteralPath $licenseFile -PathType Leaf) {
            $files += $licenseFile
            $hasPackageTerms = $true
        } else {
            $gaps.Add("$label declares a license file missing from its cached package.")
        }
    }
    foreach ($file in ($files | Sort-Object -Unique)) {
        $relative = [IO.Path]::GetRelativePath($root, $file).Replace('\', '/')
        if ($relative -match '^(licen[cs]e|copying|unlicense)[^/]*$') {
            $hasPackageTerms = $true
        }
        $references.Add((Add-Notice "$label | $relative" ([IO.File]::ReadAllText($file))))
    }

    $upstreamFiles = @()
    $vcsFile = Join-Path $root '.cargo_vcs_info.json'
    if (Test-Path -LiteralPath $vcsFile -PathType Leaf) {
        $commit = (Get-Content -LiteralPath $vcsFile -Raw | ConvertFrom-Json).git.sha1
        $upstreamFiles = @($upstream | Where-Object { $_.Commit -eq $commit -and $package.name -in $_.Crates })
        foreach ($notice in $upstreamFiles) {
            $references.Add((Add-Notice "$label | upstream $($notice.File)" $notice.Text $notice.Source))
            if ($notice.File -match '^LICENSE(?:-MIT|-APACHE)?$') {
                $hasPackageTerms = $true
            }
        }
    }
    if ($package.name -match '^accesskit(?:_|$)' -or $package.name -eq 'gl_generator') {
        $source = if ($package.name -eq 'gl_generator') { 'lib.rs' } else { 'src/lib.rs' }
        $header = (Get-Content -LiteralPath (Join-Path $root $source) -TotalCount 20) |
            Where-Object { $_ -match '^//(?: |$)' } | ForEach-Object { $_ -replace '^// ?', '' }
        $references.Add((Add-Notice "$label | $source copyright and licensing header" ($header -join "`n")))
        if (($header -match 'LICENSE\.chromium') -and $upstreamFiles.File -notcontains 'LICENSE.chromium') {
            $gaps.Add("$label cites LICENSE.chromium, which its cached package omits.")
        }
    }
    if ($package.name -eq 'khronos_api') {
        foreach ($registry in 'api/xml/wgl.xml', 'api_egl/api/egl.xml') {
            $xml = [IO.File]::ReadAllText((Join-Path $root $registry))
            if ($xml -match '(?s)(?:<comment>|<!--)\s*(Copyright.*?)(?:</comment>|-->)') {
                $references.Add((Add-Notice "$label | $registry registry notice" ($Matches[1].TrimEnd())))
            } else {
                $gaps.Add("$label has no recognized copyright header in $registry.")
            }
        }
    }

    if (-not $hasPackageTerms) {
        $gaps.Add("$label has no package-level license text in the cache or pinned upstream notices ($declaredLicense). $($package.repository)".TrimEnd())
    }

    $fileReferences = @($references | Sort-Object -Unique | ForEach-Object { "[$_]" }) -join ' '
    $buildOnly = if ($label -notin $runtime) { ' (build dependency)' } else { '' }
    $inventory.Add("$label$buildOnly | $declaredLicense $fileReferences".TrimEnd())
}

if ($lockHash -ne (Get-FileHash -LiteralPath $lockfile -Algorithm SHA256).Hash) {
    throw 'Cargo.lock changed while generating notices. Run the script again.'
}

$output = [Collections.Generic.List[string]]::new()
$output.AddRange([string[]] @(
    'Silah third-party notices'
    "Cargo target $target"
    "Cargo.lock SHA-256 $lockHash"
    ''
    'The Cargo inventory includes normal and build dependencies for this target.'
    'License expressions are from package metadata. Notices that differ only in spacing are shared.'
    'Upstream notices come from the release commits recorded by Cargo.'
    ''
    ''
    'Cargo packages'
    ''
))
$output.AddRange($inventory)
if ($gaps.Count) {
    $output.AddRange([string[]] @('', 'Gaps in cached package notices', ''))
    $output.AddRange($gaps)
}
for ($i = 0; $i -lt $texts.Count; $i++) {
    $text = $texts[$i]
    $output.AddRange([string[]] @('', ('-' * 72), "[$($i + 1)] $($text.Source)", '', $text.Body))
    if ($text.Upstream.Count) {
        $output.Add('')
        $output.AddRange($text.Upstream)
    }
}

$destination = Join-Path $assets 'notices.txt'
$content = ($output -join "`n") + "`n"
# Leave the embedded file untouched on identical builds so Cargo can reuse it.
if (![IO.File]::Exists($destination) -or ![string]::Equals([IO.File]::ReadAllText($destination), $content, [StringComparison]::Ordinal)) {
    [IO.File]::WriteAllText($destination, $content, [Text.UTF8Encoding]::new($false))
}
"Verified $destination ($($inventory.Count) crates, $($texts.Count) unique notices, $($gaps.Count) gaps)."
