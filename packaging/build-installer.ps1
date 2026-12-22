# Builds the release version of Nexis and packs it into an installer that
# needs no administrator rights: target\installer\Nexis-Setup-<version>.exe
#
#   powershell -ExecutionPolicy Bypass -File packaging\build-installer.ps1
#
# Uses cargo and the C# compiler that is part of Windows; downloads nothing.
#   -Program FILE   pack this nexis.exe instead of building one
param([string]$Program)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$out = Join-Path $root 'target\installer'
[void](New-Item -ItemType Directory -Force $out)

$version = [regex]::Match([IO.File]::ReadAllText("$root\Cargo.toml"),
    '(?ms)^\[workspace\.package\].*?^version = "([^"]+)"').Groups[1].Value
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "no usable version in Cargo.toml: '$version'" }

if (-not $Program) {
    $cargo = (Get-Command cargo -ErrorAction SilentlyContinue).Source
    if (-not $cargo) { $cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe' }
    # The C runtime goes into nexis.exe: a new PC does not have the DLL.
    # A target folder of its own keeps these flags from rebuilding the
    # development builds.
    $before = $env:RUSTFLAGS
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    Push-Location $root
    try {
        & $cargo build -p ed-app --release --locked --target-dir target\installer-build
        if ($LASTEXITCODE -ne 0) { throw 'the release build failed' }
    } finally {
        Pop-Location
        $env:RUSTFLAGS = $before
    }
    $Program = Join-Path $root 'target\installer-build\release\nexis.exe'
}
$Program = (Resolve-Path $Program).Path

$licences = Join-Path $out 'THIRD-PARTY-LICENSES.txt'
& "$PSScriptRoot\licences.ps1" -Out $licences

$info = Join-Path $out 'Version.cs'
[IO.File]::WriteAllText($info, @"
using System.Reflection;
[assembly: AssemblyTitle("Nexis Setup")]
[assembly: AssemblyProduct("Nexis")]
[assembly: AssemblyVersion("$version.0")]
[assembly: AssemblyFileVersion("$version.0")]
[assembly: AssemblyInformationalVersion("$version")]
"@)

$csc = Join-Path $env:windir 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$setup = Join-Path $out "Nexis-Setup-$version.exe"
& $csc /nologo /target:winexe /platform:anycpu /optimize+ /warn:4 /warnaserror+ `
    "/out:$setup" "/win32icon:$root\assets\brand\nexis.ico" "/win32manifest:$PSScriptRoot\setup.manifest" `
    "/resource:$Program,nexis.exe" "/resource:$licences,THIRD-PARTY-LICENSES.txt" `
    /reference:System.Windows.Forms.dll /reference:System.Drawing.dll `
    /reference:System.Core.dll /reference:Microsoft.CSharp.dll `
    "$PSScriptRoot\Setup.cs" $info
if ($LASTEXITCODE -ne 0) { throw 'the installer could not be compiled' }
"$setup  ($([math]::Round((Get-Item $setup).Length / 1MB, 1)) MB)"
"It is not signed: Windows SmartScreen will warn until it is."
