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

Compress-Archive -Force -DestinationPath "$Out\RBeaver-windows-x64.zip" -Path `
    $Exe, $Cli, "$root\LICENSE-MIT", "$root\LICENSE-APACHE", "$root\README.md", "$root\assets\fonts\Noto-LICENSE.txt"

& $Iscc /Qp "/DVersion=$Version" "/DExe=$Exe" "/DCli=$Cli" "/O$Out" "$PSScriptRoot\rbeaver.iss"
if ($LASTEXITCODE) { throw "Inno Setup failed ($LASTEXITCODE)" }
