# Refresh dist/LaserNest from the final build and documentation, rebuild the portable zip and
# rewrite dist/SHA256SUMS.txt for the executable, zip and the two reference output PDFs.
param(
    [string]$Root = 'C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs',
    [string]$BaseOutput = 'C:\Users\NielsLinnemann\Documents\Laser\2026-12-22\LaserNest_Output_20261228-214144',
    [string]$DemoOutput = 'C:\Users\NielsLinnemann\Documents\Laser\2026-12-22\LaserNest_Output_20261228-213511'
)
$ErrorActionPreference = 'Stop'
$dist = Join-Path $Root 'dist'
$pkg = Join-Path $dist 'LaserNest'
$zip = Join-Path $dist 'LaserNest-portable-win64.zip'
foreach ($path in @($Root, $dist, $pkg, $BaseOutput, $DemoOutput)) {
    if (-not (Test-Path -LiteralPath $path)) { throw "missing required path: $path" }
}
if ((Resolve-Path -LiteralPath $pkg).Path -ne $pkg) { throw "unexpected package path $pkg" }

$sourceExe = Join-Path $Root 'target\release\LaserNest.exe'
$packageExe = Join-Path $pkg 'LaserNest.exe'
$exeMatches = (Test-Path -LiteralPath $packageExe) -and
    ((Get-FileHash -LiteralPath $sourceExe -Algorithm SHA256).Hash -eq (Get-FileHash -LiteralPath $packageExe -Algorithm SHA256).Hash)
if (-not $exeMatches) {
    # Only overwrite when the binary differs, so a running copy of the packaged app does not block
    # re-packaging documentation-only changes.
    Copy-Item -LiteralPath $sourceExe -Destination $packageExe -Force
}
foreach ($file in @('README.md', 'LICENSE', 'THIRD_PARTY_NOTICES.md')) {
    Copy-Item -LiteralPath (Join-Path $Root $file) -Destination (Join-Path $pkg $file) -Force
}
New-Item -ItemType Directory -Force -Path (Join-Path $pkg 'docs') | Out-Null
Copy-Item -LiteralPath (Join-Path $Root 'docs\VERIFICATION.md') -Destination (Join-Path $pkg 'docs\VERIFICATION.md') -Force
Copy-Item -LiteralPath (Join-Path $Root 'docs\RELEASE_NOTES_0.2.0.md') -Destination (Join-Path $pkg 'docs\RELEASE_NOTES_0.2.0.md') -Force
$pkgShots = Join-Path $pkg 'docs\screenshots'
New-Item -ItemType Directory -Force -Path $pkgShots | Out-Null
Get-ChildItem -LiteralPath (Join-Path $Root 'docs\screenshots') -File | ForEach-Object {
    Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $pkgShots $_.Name) -Force
}

$licenses = Join-Path $pkg 'licenses'
if (Test-Path -LiteralPath $licenses) { Remove-Item -LiteralPath $licenses -Recurse -Force }
Copy-Item -LiteralPath (Join-Path $Root 'licenses') -Destination $licenses -Recurse

if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
Compress-Archive -Path $pkg -DestinationPath $zip -CompressionLevel Optimal
Write-Output ("packaged {0} ({1:N0} bytes)" -f $zip, (Get-Item -LiteralPath $zip).Length)

# Stable copies of the two reference deliverables beside the portable package: the vector PDFs and
# the DXF hand-off archives produced by research/export_dxf_handoff.py.
$baseName = Split-Path -Leaf $BaseOutput
$demoName = Split-Path -Leaf $DemoOutput
$baseStamp = $baseName -replace '^LaserNest_Output_', ''
$demoStamp = $demoName -replace '^LaserNest_Output_', ''
$basePdfCopy = Join-Path $dist ("LaserNest_Preview_base_{0}.pdf" -f $baseStamp)
$demoPdfCopy = Join-Path $dist ("LaserNest_Preview_demo_{0}.pdf" -f $demoStamp)
Copy-Item -LiteralPath (Join-Path $BaseOutput 'LaserNest_Preview.pdf') -Destination $basePdfCopy -Force
Copy-Item -LiteralPath (Join-Path $DemoOutput 'LaserNest_Preview.pdf') -Destination $demoPdfCopy -Force
$handoffDir = Split-Path -Parent $BaseOutput
$baseHandoff = Join-Path $handoffDir ("LaserNest_DXF_{0}.zip" -f $baseStamp)
$demoHandoff = Join-Path $handoffDir ("LaserNest_DXF_{0}.zip" -f $demoStamp)
$baseHandoffCopy = Join-Path $dist ("LaserNest_DXF_{0}.zip" -f $baseStamp)
$demoHandoffCopy = Join-Path $dist ("LaserNest_DXF_{0}.zip" -f $demoStamp)
foreach ($entry in @(@($baseHandoff, $baseHandoffCopy), @($demoHandoff, $demoHandoffCopy))) {
    if (Test-Path -LiteralPath $entry[0]) {
        Copy-Item -LiteralPath $entry[0] -Destination $entry[1] -Force
    } elseif (-not (Test-Path -LiteralPath $entry[1])) {
        Write-Warning "hand-off zip not found and no existing copy in dist: $($entry[0])"
    }
}

$lines = @()
$lines += "{0}  LaserNest/LaserNest.exe" -f (Get-FileHash -LiteralPath (Join-Path $pkg 'LaserNest.exe') -Algorithm SHA256).Hash
$lines += "{0}  LaserNest-portable-win64.zip" -f (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
$lines += "{0}  {1}/LaserNest_Preview.pdf" -f (Get-FileHash -LiteralPath (Join-Path $BaseOutput 'LaserNest_Preview.pdf') -Algorithm SHA256).Hash, (Split-Path -Leaf $BaseOutput)
$lines += "{0}  {1}/LaserNest_Preview.pdf" -f (Get-FileHash -LiteralPath (Join-Path $DemoOutput 'LaserNest_Preview.pdf') -Algorithm SHA256).Hash, (Split-Path -Leaf $DemoOutput)
$lines += "{0}  LaserNest_Preview_base_{1}.pdf" -f (Get-FileHash -LiteralPath $basePdfCopy -Algorithm SHA256).Hash, $baseStamp
$lines += "{0}  LaserNest_Preview_demo_{1}.pdf" -f (Get-FileHash -LiteralPath $demoPdfCopy -Algorithm SHA256).Hash, $demoStamp
foreach ($copy in @($baseHandoffCopy, $demoHandoffCopy)) {
    if (Test-Path -LiteralPath $copy) {
        $lines += "{0}  {1}" -f (Get-FileHash -LiteralPath $copy -Algorithm SHA256).Hash, (Split-Path -Leaf $copy)
    }
}
$sums = Join-Path $dist 'SHA256SUMS.txt'
[System.IO.File]::WriteAllText($sums, ($lines -join "`n") + "`n", (New-Object System.Text.UTF8Encoding($false)))
Write-Output '--- SHA256SUMS.txt ---'
Get-Content -LiteralPath $sums
