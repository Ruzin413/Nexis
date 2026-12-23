# Collects the licence texts of everything inside the program into one file:
# the Rust crates it links on Windows or on Linux, and the bundled fonts and icons.
# Reads only the local cargo registry and this repository; needs no network.
#
#   powershell -ExecutionPolicy Bypass -File packaging\licences.ps1 [-Out FILE]
#   pwsh packaging/licences.ps1 -Platform x86_64-unknown-linux-gnu
#
# Also writes the names alone to crates\app\licences.txt, which the program
# shows; run it before a release build.
#
# Ends with a list of licences that need attention.
param([string]$Out, [string]$Platform = 'x86_64-pc-windows-msvc')
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (-not $Out) { $Out = Join-Path $root 'target/installer/THIRD-PARTY-LICENSES.txt' }
[void](New-Item -ItemType Directory -Force (Split-Path $Out))
$cargo = (Get-Command cargo -ErrorAction SilentlyContinue).Source
if (-not $cargo) { $cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe' }

# Licences that ask only for their text to be passed on.
$simple = 'MIT', 'MIT-0', 'Apache-2.0', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC', 'Zlib', '0BSD',
    'Unlicense', 'CC0-1.0', 'BSL-1.0', 'Unicode-3.0', 'NCSA'

# Whether a licence expression can be met with simple licences alone.
function Test-Simple([string]$expression) {
    $tokens = [regex]::Matches(($expression -replace '/', ' OR '), '\(|\)|[^\s()]+') |
        ForEach-Object Value
    $code = foreach ($t in $tokens) {
        switch -CaseSensitive ($t) {
            '(' { '(' }
            ')' { ')' }
            'OR' { '-or' }
            'AND' { '-and' }
            'WITH' { 'WITH' }
            default { if ($simple -ccontains $t) { '$true' } else { '$false' } }
        }
    }
    # "Apache-2.0 WITH LLVM-exception" only allows more than Apache-2.0 does.
    $text = ($code -join ' ') -replace 'WITH \$(true|false)', ''
    # `-and` and `-or` bind equally in PowerShell; SPDX binds AND tighter.
    if ($text -match '-and' -and $text -match '-or' -and $text -notmatch '\(') { return $false }
    [bool](Invoke-Expression $text)
}

Push-Location $root
try {
    [Console]::OutputEncoding = [Text.Encoding]::UTF8
    $json = & $cargo metadata --format-version 1 --locked --offline --filter-platform $Platform
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
} finally { Pop-Location }
if ($PSVersionTable.PSEdition -eq 'Core') {
    $meta = $json -join "`n" | ConvertFrom-Json -AsHashtable
} else {
    # ConvertFrom-Json in Windows PowerShell stops at 2 MB, and this is more.
    Add-Type -AssemblyName System.Web.Extensions
    $reader = New-Object System.Web.Script.Serialization.JavaScriptSerializer
    $reader.MaxJsonLength = [int]::MaxValue
    $reader.RecursionLimit = 200
    $meta = $reader.DeserializeObject($json -join "`n")
}

$packages = @{}
foreach ($p in $meta['packages']) { $packages[$p['id']] = $p }
$nodes = @{}
foreach ($n in $meta['resolve']['nodes']) { $nodes[$n['id']] = $n }

# What the program links: normal dependencies, not those of builds and tests.
$app = ($meta['packages'] | Where-Object { $_['name'] -eq 'ed-app' })['id']
$seen = New-Object 'System.Collections.Generic.HashSet[string]'
$queue = New-Object 'System.Collections.Generic.Queue[string]'
$queue.Enqueue($app); [void]$seen.Add($app)
while ($queue.Count) {
    foreach ($d in $nodes[$queue.Dequeue()]['deps']) {
        $normal = $d['dep_kinds'] | Where-Object { $null -eq $_['kind'] }
        if ($normal -and $seen.Add($d['pkg'])) { $queue.Enqueue($d['pkg']) }
    }
}
$third = $seen | ForEach-Object { $packages[$_] } | Where-Object { $_['source'] } |
    Sort-Object { $_['name'] }, { $_['version'] }

$texts = [ordered]@{}   # text -> names of the crates that carry it
$list = New-Object System.Collections.Generic.List[string]
$attention = New-Object System.Collections.Generic.List[string]
function Add-Text([string]$text, [string]$owner) {
    $text = ($text -replace "`r`n?", "`n").Trim()
    if (-not $texts.Contains($text)) { $texts[$text] = New-Object System.Collections.Generic.List[string] }
    if (-not $texts[$text].Contains($owner)) { $texts[$text].Add($owner) }
}
$noText = New-Object System.Collections.Generic.List[string]
foreach ($p in $third) {
    $name = "$($p['name']) $($p['version'])"
    $licence = $p['license']
    if (-not $licence) { $licence = "(not stated; file: $($p['license_file']))" }
    $list.Add("$name  -  $licence  -  $($p['repository'])")
    if (-not $p['license']) { $attention.Add("${name}: no licence stated, only $($p['license_file'])") }
    elseif (-not (Test-Simple $licence)) { $attention.Add("${name}: $licence") }
    $folder = Split-Path $p['manifest_path']
    $files = @(Get-ChildItem -LiteralPath $folder -Recurse -Depth 1 -File |
        Where-Object { $_.Name -match '^(licen[cs]e|copying|notice|unlicen[cs]e|copyright)' -and
            $_.Extension -notin '.rs', '.py', '.js', '.html' -and $_.Length -lt 200KB })
    foreach ($f in $files) { Add-Text ([IO.File]::ReadAllText($f.FullName)) $name }
    if (-not $files) {
        $by = $p['authors'] -join ', '
        $noText.Add("${name}: $licence$(if ($by) { "  -  $by" })")
    }
}

# Bundled files that no crate brings.
$list.Add('Carlito (font)  -  OFL-1.1')
Add-Text ([IO.File]::ReadAllText("$root/assets/fonts/OFL-Carlito.txt")) 'Carlito (font)'
$list.Add('Noto Sans Devanagari (font)  -  OFL-1.1')
Add-Text ([IO.File]::ReadAllText("$root/assets/fonts/OFL-NotoSansDevanagari.txt")) 'Noto Sans Devanagari (font)'
foreach ($font in @(
        @('Liberation Sans, Serif and Mono (fonts)', 'OFL-1.1', 'OFL-Liberation.txt'),
        @('Caladea (font)', 'Apache-2.0', 'LICENSE-Caladea.txt'),
        @('Gelasio (font)', 'OFL-1.1', 'OFL-Gelasio.txt'),
        @('STIX Two Math (font)', 'OFL-1.1', 'OFL-STIXTwoMath.txt'))) {
    $list.Add("$($font[0])  -  $($font[1])")
    Add-Text ([IO.File]::ReadAllText("$root/assets/fonts/$($font[2])")) $font[0]
}
$list.Add('Icons (crates/ui/icons)  -  see their licence below')
Add-Text ([IO.File]::ReadAllText("$root/crates/ui/icons/LICENSE")) 'Icons'
$list.Add('SQLite (inside libsqlite3-sys)  -  public domain')

$line = '=' * 78
$o = New-Object System.Text.StringBuilder
[void]$o.Append("Nexis contains the following software, fonts and icons.`n`n")
[void]$o.Append(($list -join "`n") + "`n")
if ($noText.Count) {
    [void]$o.Append("`nThese come without a licence file; the standard text of the named licence,`nprinted below for other parts, applies:`n`n" + ($noText -join "`n") + "`n")
}
foreach ($t in $texts.Keys) {
    [void]$o.Append("`n$line`n$($texts[$t] -join ', ')`n$line`n`n$t`n")
}
# The short list the program itself shows, in Settings, About.
$short = @($list | ForEach-Object { ($_ -split '  -  ')[0..1] -join '  -  ' })
[IO.File]::WriteAllText("$root/crates/app/licences.txt", ($short -join "`n") + "`n", (New-Object Text.UTF8Encoding $false))
# The editors of Windows want its line ends and a mark for UTF-8.
$windows = $Platform -match 'windows'
$text = if ($windows) { $o.ToString().Replace("`n", "`r`n") } else { $o.ToString() }
[IO.File]::WriteAllText($Out, $text, (New-Object Text.UTF8Encoding $windows))

"$(@($third).Count) crates, $($texts.Count) different texts, $([int]((Get-Item $Out).Length / 1KB)) KB: $Out"
"No licence file in the package ($($noText.Count)):"; $noText | ForEach-Object { "  $_" }
"Needs attention ($($attention.Count)):"; $attention | ForEach-Object { "  $_" }
