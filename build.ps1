# Builds LevroidCast.exe and LevroidCastSetup.exe into dist\
param([switch]$Test)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
New-Item -ItemType Directory -Force dist | Out-Null

if ($Test) {
    cargo test --workspace
    if ($LASTEXITCODE) { throw "cargo test failed" }
}
cargo build --release -p levroid-app
if ($LASTEXITCODE) { throw "cargo build levroid-app failed" }
Copy-Item target\release\LevroidCast.exe dist\LevroidCast.exe -Force

cargo build --release -p levroid-setup
if ($LASTEXITCODE) { throw "cargo build levroid-setup failed" }
Copy-Item target\release\LevroidCastSetup.exe dist\LevroidCastSetup.exe -Force

Get-ChildItem dist\*.exe | ForEach-Object { '{0,-24} {1,6:N2} MB  {2}' -f $_.Name, ($_.Length / 1MB), (Get-FileHash $_ -Algorithm SHA256).Hash }
