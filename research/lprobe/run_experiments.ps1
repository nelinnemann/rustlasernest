# Run the lprobe experiment matrix sequentially and log one RESULT line per run.
# Usage: powershell -NoProfile -File research\lprobe\run_experiments.ps1 [-Only name1,name2]
param([string]$Only = "")

$ErrorActionPreference = "Continue"
$root = "C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs"
$exe = Join-Path $root "research\lprobe_target\release\lprobe.exe"
$rust = Join-Path $root "research\lprobe\parts_8mm_rust.json"
$pygeom = Join-Path $root "research\lprobe\parts_8mm_python.json"
$outdir = Join-Path $root "research\lprobe_out"
$log = Join-Path $outdir "experiments_summary.log"

$experiments = @(
    @{ n = "mirror_s1_45";       p = $rust;   a = "--mirror --seconds 45 --seed 1 --rotations 4" },
    @{ n = "mirror_s2_45";       p = $rust;   a = "--mirror --seconds 45 --seed 2 --rotations 4" },
    @{ n = "mirror_s3_45";       p = $rust;   a = "--mirror --seconds 45 --seed 3 --rotations 4" },
    @{ n = "mirror_rot8_45";     p = $rust;   a = "--mirror --seconds 45 --seed 0 --rotations 8" },
    @{ n = "mirror_thorough90";  p = $rust;   a = "--mirror --seconds 90 --seed 0 --rotations 4" },
    @{ n = "mirror_quickstart";  p = $rust;   a = "--mirror --seconds 45 --seed 0 --rotations 4 --quick-start" },
    @{ n = "mirror_warm000";     p = $rust;   a = "--mirror --seconds 45 --seed 0 --rotations 4 --warm-fraction 0.0" },
    @{ n = "mirror_warm030";     p = $rust;   a = "--mirror --seconds 45 --seed 0 --rotations 4 --warm-fraction 0.3" },
    @{ n = "mirror_compress00";  p = $rust;   a = "--mirror --seconds 45 --seed 0 --rotations 4 --compress-fraction 0.0" },
    @{ n = "mirror_compress50";  p = $rust;   a = "--mirror --seconds 45 --seed 0 --rotations 4 --compress-fraction 0.5" },
    @{ n = "mirror_window1";     p = $rust;   a = "--mirror --seconds 45 --seed 0 --rotations 4 --window 1" },
    @{ n = "nomirror_rot8_45";   p = $rust;   a = "--seconds 45 --seed 0 --rotations 8" },
    @{ n = "nomirror_s1_45";     p = $rust;   a = "--seconds 45 --seed 1 --rotations 4" },
    @{ n = "python_geom_nomirror"; p = $pygeom; a = "--seconds 45 --seed 0 --rotations 4" },
    @{ n = "python_geom_mirror";   p = $pygeom; a = "--mirror --seconds 45 --seed 0 --rotations 4" }
)

$filter = @()
if ($Only -ne "") { $filter = $Only -split "," }
Write-Output "DEBUG count=$($experiments.Count) only=[$($filter -join ',')] first=[$($experiments[0].n)]"

foreach ($e in $experiments) {
    $name = $e.n
    if ($filter.Count -gt 0 -and ($filter -notcontains $name)) { continue }
    $json = Join-Path $outdir "$name.json"
    $runlog = Join-Path $outdir "$name.log"
    Write-Output "=== RUN $name $(Get-Date -Format 'HH:mm:ss') ==="
    $a = @("--parts", $e.p, "--out", $json, "--tag", $name) + ($e.a -split " ")
    & $exe @a 1> $runlog 2>&1
    $code = $LASTEXITCODE
    $result = Select-String -Path $runlog -Pattern '^RESULT ' | ForEach-Object { $_.Line }
    if ($result) {
        Add-Content -Path $log -Value $result
        Write-Output $result
    } else {
        Add-Content -Path $log -Value "RESULT_FAILED $name exit=$code"
        Write-Output "FAILED $name exit=$code"
        Get-Content $runlog -Tail 5
    }
}
Write-Output "=== DONE $(Get-Date -Format 'HH:mm:ss') ==="
