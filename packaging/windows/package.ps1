# Makes the installer and the .zip from a release binary.
# Usage: package.ps1 <rbeaver.exe> <version> <output dir> [path to ISCC.exe]; rbeaver-cli.exe is taken from the same folder
param([string]$Exe, [string]$Version, [string]$Out, [string]$Iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe")
$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\..\.."
$Exe = Resolve-Path $Exe
$Cli = Resolve-Path (Join-Path (Split-Path $Exe) 'rbeaver-cli.exe')
$Out = (New-Item -ItemType Directory -Force $Out).FullName

$got = & $Exe --version | Out-String
if ($got.Trim() -ne "rbeaver $Version") { throw "expected rbeaver $Version, the program says '$($got.Trim())'" }
$got = & $Cli --version | Out-String
if ($got.Trim() -ne "rbeaver-cli $Version") { throw "expected rbeaver-cli $Version, the program says '$($got.Trim())'" }

# a program that was just built can be locked for a moment, for example by a virus scanner
for ($try = 1; ; $try++) {
    try {
        Compress-Archive -Force -DestinationPath "$Out\RBeaver-windows-x64.zip" -Path `
            $Exe, $Cli, "$root\LICENSE-MIT", "$root\LICENSE-APACHE", "$root\README.md", "$root\assets\fonts\Noto-LICENSE.txt"
        break
    } catch {
        if ($try -ge 6) { throw }
        Write-Host "Packing failed, trying again: $_"
        Start-Sleep -Seconds 5
    }
}

# the installer's licence page: every licence in full, from the files in the repository
$license = Join-Path ([IO.Path]::GetTempPath()) "rbeaver-license-$PID.txt"
$line = '=' * 50
@(
    'RBeaver is free and open-source software. You may use it under the MIT License or the Apache License 2.0, at your option.'
    'The fonts that come with it, Noto Sans and Noto Sans Mono, are under the SIL Open Font License 1.1.'
    'All three licences follow.'
    foreach ($file in 'LICENSE-MIT', 'LICENSE-APACHE', 'assets\fonts\Noto-LICENSE.txt') {
        '', $line, ''
        (Get-Content -Raw -Encoding UTF8 "$root\$file").Trim("`r`n".ToCharArray())
    }
) | Set-Content -Encoding UTF8 $license
try {
    & $Iscc /Qp "/DVersion=$Version" "/DExe=$Exe" "/DCli=$Cli" "/DLicense=$license" "/O$Out" "$PSScriptRoot\rbeaver.iss"
    if ($LASTEXITCODE) { throw "Inno Setup failed ($LASTEXITCODE)" }
} finally { Remove-Item $license }
