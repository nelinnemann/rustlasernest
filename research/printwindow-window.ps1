# Capture one process's top-level window with PrintWindow (works even when another window is in
# front), and report whether it was foreground. No window is activated or moved.
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File research\printwindow-window.ps1 -ProcessName LaserNest -OutFile evidence\x.png
param(
    [string]$ProcessName = 'LaserNest',
    [Parameter(Mandatory = $true)][string]$OutFile
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class PrintWindowCapture
{
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }

    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int count);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdcBlt, uint flags);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hWnd, ref POINT point);
    [DllImport("user32.dll")] public static extern bool GetWindowPlacement(IntPtr hWnd, ref WINDOWPLACEMENT placement);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int command);

    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X; public int Y; }
    [StructLayout(LayoutKind.Sequential)] public struct WINDOWPLACEMENT {
        public int length; public int flags; public int showCmd;
        public POINT ptMinPosition; public POINT ptMaxPosition; public RECT rcNormalPosition;
    }

    public static string Title(IntPtr hwnd)
    {
        StringBuilder buffer = new StringBuilder(512);
        GetWindowText(hwnd, buffer, buffer.Capacity);
        return buffer.ToString();
    }
}
"@

$process = Get-Process -Name $ProcessName -ErrorAction Stop |
    Where-Object { $_.MainWindowHandle -ne 0 } |
    Select-Object -First 1
if (-not $process) { throw "No top-level window found for process '$ProcessName'." }

$hwnd = $process.MainWindowHandle
$foreground = [PrintWindowCapture]::GetForegroundWindow()
Write-Output ("window title: {0}" -f [PrintWindowCapture]::Title($hwnd))
Write-Output ("foreground title: {0}" -f [PrintWindowCapture]::Title($foreground))
Write-Output ("window is foreground: {0}" -f ($foreground -eq $hwnd))
Write-Output ("window visible: {0}" -f [PrintWindowCapture]::IsWindowVisible($hwnd))

$rect = New-Object PrintWindowCapture+RECT
if (-not [PrintWindowCapture]::GetWindowRect($hwnd, [ref]$rect)) { throw 'GetWindowRect failed.' }
$width = $rect.Right - $rect.Left
$height = $rect.Bottom - $rect.Top
if ($width -le 0 -or $height -le 0) { throw "Invalid window size ${width}x${height}." }

$bitmap = New-Object System.Drawing.Bitmap $width, $height, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
$hdc = $graphics.GetHdc()
try {
    $ok = [PrintWindowCapture]::PrintWindow($hwnd, $hdc, 2)  # PW_RENDERFULLCONTENT
    if (-not $ok) { $ok = [PrintWindowCapture]::PrintWindow($hwnd, $hdc, 0) }
}
finally {
    $graphics.ReleaseHdc($hdc)
    $graphics.Dispose()
}
$directory = Split-Path -Parent $OutFile
if ($directory) { New-Item -ItemType Directory -Force -Path $directory | Out-Null }
$bitmap.Save($OutFile, [System.Drawing.Imaging.ImageFormat]::Png)
$bitmap.Dispose()
Write-Output ("PrintWindow={0} saved={1} size={2}x{3}" -f $ok, $OutFile, $width, $height)
