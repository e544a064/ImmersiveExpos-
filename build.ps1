# Builds ImmersiveExposé with whichever Windows toolchain is available.
# Preference: MSVC if its linker is on PATH, otherwise the GNU target.
$ErrorActionPreference = "Stop"
Set-Location (Split-Path -Parent $MyInvocation.MyCommand.Path)

$target = "x86_64-pc-windows-msvc"
if (-not (Get-Command link.exe -ErrorAction SilentlyContinue)) {
    $target = "x86_64-pc-windows-gnu"
    if (-not (Get-Command gcc.exe -ErrorAction SilentlyContinue)) {
        Write-Error "No C linker found. Install Visual Studio Build Tools (C++) or MinGW-w64, or run cargo build from a developer prompt."
        exit 1
    }
}

Write-Host "Building for $target ..."
cmd /c "cargo build --release --target $target 2>&1"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$exe = Join-Path $PWD "target\$target\release\ImmersiveExposé.exe"
Write-Host "Done: $exe"
