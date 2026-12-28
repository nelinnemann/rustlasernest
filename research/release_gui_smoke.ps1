# Release-exe GUI smoke test: launch LaserNest.exe (no CLI args) with the autorun hook,
# wait for the pipeline to finish, capture the window with BitBlt, stop only our process.
$ErrorActionPreference = 'Stop'
$root = 'C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs'
$exe = Join-Path $root 'target\release\LaserNest.exe'
$src = Join-Path $root 'research\release-gui-smoke-source'
$evidence = Join-Path $root 'research\release-gui-smoke'
New-Item -ItemType Directory -Force -Path $evidence | Out-Null

if (Test-Path -LiteralPath $src) { Remove-Item -LiteralPath $src -Recurse -Force }
New-Item -ItemType Directory -Path $src | Out-Null
$dataset = 'C:\Users\NielsLinnemann\Documents\Laser\2026-12-22'
$patterns = @('10088_*', '10234_*', 'PN-010334_Sideplade_Top_Chock_4mm_*', '10228_*', '10251_*')
foreach ($pat in $patterns) {
    $f = Get-ChildItem -LiteralPath $dataset -Filter $pat | Select-Object -First 1
    if (-not $f) { throw "missing fixture $pat" }
    Copy-Item -LiteralPath $f.FullName -Destination (Join-Path $src $f.Name)
}

$stdout = Join-Path $evidence 'autorun.out'
$stderr = Join-Path $evidence 'autorun.err'
Remove-Item $stdout, $stderr -ErrorAction SilentlyContinue
$env:LASERNEST_AUTORUN = '1'
$env:LASERNEST_AUTORUN_SOURCE = $src
$env:LASERNEST_AUTORUN_PAGE = 'summary'
$env:LASERNEST_AUTORUN_VIEW = 'page'

$proc = Start-Process -FilePath $exe -PassThru -RedirectStandardOutput $stdout -RedirectStandardError $stderr
Write-Output ("started pid={0} exe={1}" -f $proc.Id, $exe)
$deadline = (Get-Date).AddSeconds(180)
$log = ''
do {
    Start-Sleep -Milliseconds 250
    $log = Get-Content $stderr -Raw -ErrorAction SilentlyContinue
    if ($log -match '\[lasernest-autorun\] (finished|failed)') { break }
} while ((Get-Date) -lt $deadline)
Write-Output '--- autorun stderr ---'
Write-Output $log
$ok = ($log -match '\[lasernest-autorun\] finished')
Start-Sleep -Milliseconds 2500
$raw = Join-Path $evidence 'finished-raw.png'
Remove-Item $raw -ErrorAction SilentlyContinue
& powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $root 'research\printwindow-window.ps1') -ProcessName 'LaserNest' -OutFile $raw
if (Test-Path -LiteralPath $raw) {
    Add-Type -AssemblyName System.Drawing
    $img = [System.Drawing.Image]::FromFile($raw)
    $w = [Math]::Min(1500, $img.Width - 16)
    $h = [Math]::Min(1015, $img.Height - 24)
    $bmp = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.DrawImage($img, (New-Object System.Drawing.Rectangle 0, 0, $w, $h), (New-Object System.Drawing.Rectangle 8, 8, $w, $h), [System.Drawing.GraphicsUnit]::Pixel)
    $g.Dispose(); $img.Dispose()
    $final = Join-Path $evidence 'finished.png'
    $bmp.Save($final, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    Write-Output ("captured {0}" -f $final)
} else {
    Write-Output 'window capture failed (autorun log still proves completion)'
}
if ($proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
if (-not $ok) { Write-Output 'RESULT: FAILED'; exit 1 }
Write-Output 'RESULT: PASS'
exit 0
