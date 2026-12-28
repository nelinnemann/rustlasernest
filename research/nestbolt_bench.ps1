# Benchmark Nestbolt CLI on one material/thickness group of the real dataset.
# Research oracle only; writes only under research\nestbolt-out-<thickness>.
param(
    [Parameter(Mandatory = $true)][double]$Thickness,
    [int]$Seconds = 20,
    [int]$Threads = 1,
    [string]$Material = 'S235JR',
    [string]$SourceFolder = 'C:\Users\NielsLinnemann\Documents\Laser\2026-12-22',
    [double]$Margin = 10,
    [double]$ExtraWidth = 0,
    [double]$ExtraHeight = 0
)
$ErrorActionPreference = 'Continue'
$root = 'C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs'
$exe = Join-Path $root 'research\nestbolt-cli\nestbolt.exe'
$dataset = $SourceFolder
$out = Join-Path $root ("research\nestbolt-out-" + $Thickness)
if (Test-Path -LiteralPath $out) { Remove-Item -LiteralPath $out -Recurse -Force }

$files = @()
foreach ($f in Get-ChildItem -LiteralPath $dataset -File -Filter '*.dxf') {
    $stem = [IO.Path]::GetFileNameWithoutExtension($f.Name)
    # <item>_<description>_<thickness>mm_<material>_<quantity>stk
    $tail = $stem -split '_'
    $n = $tail.Count
    if ($n -lt 4) { continue }
    $mat = $tail[$n - 2]
    $qty = [int](($tail[$n - 1]) -replace 'stk$', '')
    $th = [double](($tail[$n - 3]) -replace 'mm$', '')
    if ($mat -eq 'Steel') { $mat = 'S235JR' }
    if ([math]::Abs($th - $Thickness) -lt 1e-6 -and $mat -eq $Material) {
        $files += [pscustomobject]@{ Path = $f.FullName; Stem = $stem; Qty = $qty }
    }
}
if ($files.Count -eq 0) { throw "no files for $Material $Thickness mm" }
$argsList = @('nest')
foreach ($f in $files) { $argsList += $f.Path }
$sheetSpec = ("{0}x{1}" -f (1500 + $ExtraWidth), (3000 + $ExtraHeight))
$argsList += @('--sheet', $sheetSpec, '--margin', "$Margin", '--spacing', "$Thickness", '--rotations', '0,90,180,270', '--seconds', "$Seconds", '--threads', "$Threads", '--layers', '0', '--dxf-unit-mm', '1', '--out-dir', $out)
foreach ($f in $files) { $argsList += @('--quantity', "$($f.Stem)=$($f.Qty)") }
Write-Output ("Nestbolt: {0} files, {1} copies, {2}s, out={3}" -f $files.Count, (($files | Measure-Object Qty -Sum).Sum), $Seconds, $out)
$sw = [Diagnostics.Stopwatch]::StartNew()
$stdout = Join-Path $root ("research\nestbolt-" + $Thickness + "mm.stdout.log")
$stderr = Join-Path $root ("research\nestbolt-" + $Thickness + "mm.stderr.log")
Remove-Item $stdout, $stderr -ErrorAction SilentlyContinue
& $exe @argsList > $stdout 2> $stderr
$code = $LASTEXITCODE
$sw.Stop()
Write-Output ("exit={0} wall={1:n1}s" -f $code, $sw.Elapsed.TotalSeconds)
Write-Output '--- stdout tail ---'
if (Test-Path -LiteralPath $stdout) { Get-Content -LiteralPath $stdout -Tail 5 | ForEach-Object { $_.Substring(0, [Math]::Min(300, $_.Length)) } }
Write-Output '--- stderr tail ---'
if (Test-Path -LiteralPath $stderr) { Get-Content -LiteralPath $stderr -Tail 8 | ForEach-Object { $_.Substring(0, [Math]::Min(300, $_.Length)) } }
if (Test-Path -LiteralPath (Join-Path $out 'report.json')) {
    $r = Get-Content -LiteralPath (Join-Path $out 'report.json') -Raw | ConvertFrom-Json
    Write-Output '--- report summary ---'
    $r | Select-Object -Property * -ExcludeProperty sheets,placements,parts | ConvertTo-Json -Depth 3 | Select-Object -First 60
}
