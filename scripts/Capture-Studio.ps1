# Ambil gambar jendela Roblox Studio saja (bukan seluruh layar) untuk dikirim bot Telegram.
# PrintWindow dengan PW_RENDERFULLCONTENT menggambar isi jendela itu sendiri, jadi jendela lain yang menutupinya
# tidak ikut terekam. Hasil: JPEG di -Out. Baris terakhir stdout: "OK:<judul jendela>" atau "ERROR:<alasan>".
param([Parameter(Mandatory = $true)][string]$Out, [string]$TitleBase64 = '', [int]$MaxWidth = 1600)
$ErrorActionPreference = 'Stop'
try {
    Add-Type -AssemblyName System.Drawing
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class ProNesiaStudioShot {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
    [void][ProNesiaStudioShot]::SetProcessDPIAware()
    $title = if ($TitleBase64) { [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($TitleBase64)) } else { '' }
    $windows = @(Get-Process -Name 'RobloxStudioBeta' -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero })
    if ($windows.Count -eq 0) { Write-Output 'ERROR:Roblox Studio tidak terbuka di PC.'; exit 2 }
    # Beberapa place terbuka: pilih jendela yang judulnya memuat nama place yang dipilih di bot.
    $pick = $null
    if ($title) { $pick = $windows | Where-Object { $_.MainWindowTitle.IndexOf($title, [StringComparison]::OrdinalIgnoreCase) -ge 0 } | Select-Object -First 1 }
    if (-not $pick) { $pick = $windows[0] }
    $handle = $pick.MainWindowHandle
    if ([ProNesiaStudioShot]::IsIconic($handle)) { Write-Output 'ERROR:Jendela Studio sedang di-minimize. Buka lagi jendelanya di PC.'; exit 3 }
    $rect = New-Object ProNesiaStudioShot+RECT
    [void][ProNesiaStudioShot]::GetWindowRect($handle, [ref]$rect)
    $width = $rect.Right - $rect.Left; $height = $rect.Bottom - $rect.Top
    if ($width -lt 50 -or $height -lt 50) { Write-Output 'ERROR:Ukuran jendela Studio tidak terbaca.'; exit 4 }
    $bitmap = New-Object System.Drawing.Bitmap $width, $height
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $hdc = $graphics.GetHdc()
    $printed = [ProNesiaStudioShot]::PrintWindow($handle, $hdc, 2)
    $graphics.ReleaseHdc($hdc); $graphics.Dispose()
    if (-not $printed) { $bitmap.Dispose(); Write-Output 'ERROR:Windows menolak mengambil gambar jendela Studio.'; exit 5 }
    if ($width -gt $MaxWidth) {
        $scaledHeight = [int]($height * $MaxWidth / $width)
        $scaled = New-Object System.Drawing.Bitmap $MaxWidth, $scaledHeight
        $g = [System.Drawing.Graphics]::FromImage($scaled)
        $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g.DrawImage($bitmap, 0, 0, $MaxWidth, $scaledHeight); $g.Dispose(); $bitmap.Dispose(); $bitmap = $scaled
    }
    $codec = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/jpeg' } | Select-Object -First 1
    $parameters = New-Object System.Drawing.Imaging.EncoderParameters 1
    $parameters.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter ([System.Drawing.Imaging.Encoder]::Quality), ([long]80)
    $bitmap.Save($Out, $codec, $parameters); $bitmap.Dispose()
    Write-Output ('OK:' + $pick.MainWindowTitle)
    exit 0
} catch {
    Write-Output ('ERROR:' + $_.Exception.Message)
    exit 1
}
