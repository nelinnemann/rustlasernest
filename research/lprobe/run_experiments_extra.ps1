# Extra experiments requested by the lead: long-L-only jobs, restricted rotation
# lists, full job with [90,270].  Requires the rebuilt lprobe with --items and
# --rot-list.  Writes JSON + per-run log under research/lprobe_out and appends
# RESULT lines to experiments_extra.log.
param([string]$Only = "")

$ErrorActionPreference = "Continue"
$root = "C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs"
$exe = Join-Path $root "research\lprobe_target\release\lprobe.exe"
$rust = Join-Path $root "research\lprobe\parts_8mm_rust.json"
$outdir = Join-Path $root "research\lprobe_out"
$log = Join-Path $outdir "experiments_extra.log"
$L = "--items 10284,10285,10286,10287"

$experiments = @(
    @{ n = "L_mirror_rot90270_s0_45"; p = $rust; a = "$L --mirror --seconds 45 --seed 0 --rot-list 90,270" },
    @{ n = "L_mirror_rot90270_s1_45"; p = $rust; a = "$L --mirror --seconds 45 --seed 1 --rot-list 90,270" },
    @{ n = "L_mirror_rot90270_s2_45"; p = $rust; a = "$L --mirror --seconds 45 --seed 2 --rot-list 90,270" },
    @{ n = "L_mirror_rot90270_s0_90"; p = $rust; a = "$L --mirror --seconds 90 --seed 0 --rot-list 90,270" },
    @{ n = "L_nomirror_rot90270_s0_45"; p = $rust; a = "$L --seconds 45 --seed 0 --rot-list 90,270" },
    @{ n = "L_mirror_rot0180_s0_45";  p = $rust; a = "$L --mirror --seconds 45 --seed 0 --rot-list 0,180" },
    @{ n = "L_mirror_rot4_s0_45";     p = $rust; a = "$L --mirror --seconds 45 --seed 0 --rot-list 0,90,180,270" },
    @{ n = "F_mirror_rot90270_s0_45"; p = $rust; a = "--mirror --seconds 45 --seed 0 --rot-list 90,270" },
    @{ n = "F_mirror_rot90270_s1_45"; p = $rust; a = "--mirror --seconds 45 --seed 1 --rot-list 90,270" },
    @{ n = "F_mirror_rot90270_s0_90"; p = $rust; a = "--mirror --seconds 90 --seed 0 --rot-list 90,270" },
    @{ n = "F_nomirror_rot90270_s0_45"; p = $rust; a = "--seconds 45 --seed 0 --rot-list 90,270" }
)

$filter = @()
if ($Only -ne "") { $filter = $Only -split "," }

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
        Get-Content $runlog -Tail 6
    }
}
Write-Output "=== DONE $(Get-Date -Format 'HH:mm:ss') ==="
