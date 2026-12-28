# Release-exe GUI smoke test for the manual touch-up editor.
#
# Runs the full real dataset through the GUI (autorun hook), opens sheet 11 of
# the 1 mm S235JR group, selects piece 20, rotates it 90 degrees, drags it to
# the exact 1 mm gap above the last row (bbox lower-left 10,1804), and either
# captures the editor window (default) or applies the edit and waits for the
# regenerated package (pass -Apply).
#
# The scripted actions call the same EditorSession API as the interactive
# canvas; normal GUI use never reads these variables.
param([switch]$Apply)
$ErrorActionPreference = 'Stop'
$root = 'C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs'
$exe = Join-Path $root 'target\release\LaserNest.exe'
$src = 'C:\Users\NielsLinnemann\Documents\Laser\2026-12-22'
$evidence = Join-Path $root 'research\editor-gui-smoke'
New-Item -ItemType Directory -Force -Path $evidence | Out-Null

$tag = if ($Apply) { 'applied' } else { 'editing' }
$stdout = Join-Path $evidence ("autorun-$tag.out")
$stderr = Join-Path $evidence ("autorun-$tag.err")
Remove-Item $stdout, $stderr -ErrorAction SilentlyContinue

$env:LASERNEST_AUTORUN = '1'
$env:LASERNEST_AUTORUN_SOURCE = $src
$env:LASERNEST_AUTORUN_PAGE = '13'
$env:LASERNEST_AUTORUN_VIEW = 'page'
$env:LASERNEST_AUTORUN_EDIT = '1'
$env:LASERNEST_AUTORUN_EDIT_SELECT = '20'
$env:LASERNEST_AUTORUN_EDIT_ROTATE = '90'
$env:LASERNEST_AUTORUN_EDIT_MOVE = '10,1804'
if ($Apply) {
    $env:LASERNEST_AUTORUN_EDIT_APPLY = '1'
} else {
    Remove-Item Env:LASERNEST_AUTORUN_EDIT_APPLY -ErrorAction SilentlyContinue
}

$proc = Start-Process -FilePath $exe -PassThru -RedirectStandardOutput $stdout -RedirectStandardError $stderr
Write-Output ("started pid={0} exe={1} mode={2}" -f $proc.Id, $exe, $tag)
$deadline = (Get-Date).AddSeconds(300)
$log = ''
$ok = $false
do {
    Start-Sleep -Milliseconds 500
    $log = Get-Content $stderr -Raw -ErrorAction SilentlyContinue
    if ($log -match '\[lasernest-autorun\] editor sheet=') { break }
} while ((Get-Date) -lt $deadline)
$editor_seen = $log -match '\[lasernest-autorun\] editor sheet='
if ($editor_seen) {
    if ($Apply) { Start-Sleep -Milliseconds 500 } else { Start-Sleep -Milliseconds 1800 }
    $raw = Join-Path $evidence ("editor-$tag-raw.png")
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
        $final = Join-Path $evidence ("sheet11-editor-$tag.png")
        $bmp.Save($final, [System.Drawing.Imaging.ImageFormat]::Png)
        $bmp.Dispose()
        Write-Output ("captured {0}" -f $final)
    } else {
        Write-Output 'window capture failed'
    }
}
if ($Apply) {
    $deadline = (Get-Date).AddSeconds(300)
    do {
        Start-Sleep -Milliseconds 500
        $log = Get-Content $stderr -Raw -ErrorAction SilentlyContinue
        if ($log -match '\[lasernest-autorun\] touchup-(applied|failed)') { break }
    } while ((Get-Date) -lt $deadline)
    $ok = $log -match '\[lasernest-autorun\] touchup-applied'
} else {
    $ok = $editor_seen
}

Write-Output '--- autorun stderr (tail) ---'
($log -split "`r?`n") | Select-Object -Last 12 | ForEach-Object { Write-Output $_ }
if ($proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
if (-not $ok) { Write-Output 'RESULT: FAILED'; exit 1 }
Write-Output 'RESULT: PASS'
exit 0
