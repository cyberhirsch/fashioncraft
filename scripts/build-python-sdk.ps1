# Build the Python SDK's native module and put it inside the package:
#   python/fashioncraft_sdk/_native.pyd   (Windows)
#   python/fashioncraft_sdk/_native.so    (Linux and macOS)
# CPU only, two build jobs. The crate in python/ is its own Cargo root with its own lock, so the
# main build never compiles PyO3. Needs Python 3.10 or newer on the path (PYO3_PYTHON to pick one).
#
#   .\scripts\build-python-sdk.ps1            # debug profile (dependencies optimised)
#   .\scripts\build-python-sdk.ps1 -Release
#   python -m unittest discover -s python/tests -v
param([switch]$Release)

$root = Split-Path -Parent $PSScriptRoot
$manifest = Join-Path $root 'python\Cargo.toml'
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'python\target' }
$profileDir = if ($Release) { 'release' } else { 'debug' }

$cargoArgs = @('build', '--locked', '-j', '2', '--manifest-path', $manifest, '--target-dir', $target)
if ($Release) { $cargoArgs += '--release' }
# cargo reports progress on stderr; only its exit code says whether it failed.
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { Write-Error "cargo build failed ($LASTEXITCODE)"; exit $LASTEXITCODE }

$built = Join-Path $target $profileDir
if ($IsWindows -or $env:OS -eq 'Windows_NT') {
    $from = Join-Path $built '_native.dll'; $to = '_native.pyd'
} elseif ($IsMacOS) {
    $from = Join-Path $built 'lib_native.dylib'; $to = '_native.so'
} else {
    $from = Join-Path $built 'lib_native.so'; $to = '_native.so'
}
$dest = Join-Path $root "python\fashioncraft_sdk\$to"
Copy-Item -LiteralPath $from -Destination $dest -Force
Write-Output "Built $dest"
