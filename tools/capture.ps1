# Захват окна лаунчера без обрезки при масштабе Windows 125–200%.
# Использование:
#   powershell -File tools/capture.ps1 -Output shot.png
#   powershell -File tools/capture.ps1 -Output button.png -Crop "600,360,420,80"
param(
    [string]$Output = "shot.png",
    [string]$Crop = "",
    [string]$ProcessName = "okruga",
    [string]$WindowTitle = ""
)

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class CaptureDpi {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[CaptureDpi]::SetProcessDPIAware() | Out-Null

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public struct CaptureRect { public int Left, Top, Right, Bottom; }
public class CaptureWindow {
    public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int max);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out CaptureRect rect);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hWnd, out CaptureRect rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);

    public static IntPtr Find(uint pid, string part) {
        IntPtr found = IntPtr.Zero;
        long bestArea = 0;
        EnumWindows((h, l) => {
            uint owner; GetWindowThreadProcessId(h, out owner);
            if (owner == pid && IsWindowVisible(h)) {
                var sb = new StringBuilder(512);
                GetWindowText(h, sb, 512);
                var title = sb.ToString();
                if (title.Length > 0 && (part.Length == 0 || title.Contains(part))) {
                    CaptureRect r;
                    GetWindowRect(h, out r);
                    long area = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
                    if (area > bestArea) { bestArea = area; found = h; }
                }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
"@

$process = Get-Process $ProcessName -ErrorAction Stop | Select-Object -First 1
$hwnd = [CaptureWindow]::Find([uint32]$process.Id, $WindowTitle)
if ($hwnd -eq [IntPtr]::Zero) { throw "Окно '$WindowTitle' не найдено" }

[CaptureWindow]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds 350

$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds

$rect = New-Object CaptureRect
[CaptureWindow]::GetWindowRect($hwnd, [ref]$rect) | Out-Null
$width = $rect.Right - $rect.Left
$height = $rect.Bottom - $rect.Top

# Если окно вылезло за экран (частый случай при 125% масштабе), аккуратно
# сдвигаем его внутрь рабочей области, чтобы CopyFromScreen не дал чёрную полосу.
$margin = 16
$maxWidth = $screen.Width - $margin * 2
$maxHeight = $screen.Height - $margin * 2
$needsMove = $rect.Left -lt $margin -or $rect.Top -lt $margin -or $rect.Right -gt ($screen.Width - $margin) -or $rect.Bottom -gt ($screen.Height - $margin)
if ($needsMove) {
    $targetWidth = [Math]::Min($width, $maxWidth)
    $targetHeight = [Math]::Min($height, $maxHeight)
    $x = [Math]::Max($margin, [Math]::Min($rect.Left, $screen.Width - $targetWidth - $margin))
    $y = [Math]::Max($margin, [Math]::Min($rect.Top, $screen.Height - $targetHeight - $margin))
    [CaptureWindow]::SetWindowPos($hwnd, [IntPtr]::Zero, $x, $y, $targetWidth, $targetHeight, 0x0040) | Out-Null
    Start-Sleep -Milliseconds 400
    [CaptureWindow]::GetWindowRect($hwnd, [ref]$rect) | Out-Null
    $width = $rect.Right - $rect.Left
    $height = $rect.Bottom - $rect.Top
}

$bitmap = New-Object System.Drawing.Bitmap($width, $height)
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
$hdc = $graphics.GetHdc()
$printed = [CaptureWindow]::PrintWindow($hwnd, $hdc, 2)
$graphics.ReleaseHdc($hdc)
if (-not $printed) {
    $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size)
}

if ($Crop -ne "") {
    $parts = $Crop.Split(",") | ForEach-Object { [int]$_.Trim() }
    $cropRect = New-Object System.Drawing.Rectangle($parts[0], $parts[1], $parts[2], $parts[3])
    $cropped = $bitmap.Clone($cropRect, $bitmap.PixelFormat)
    $bitmap.Dispose()
    $bitmap = $cropped
}

$path = [System.IO.Path]::GetFullPath($Output)
$finalWidth = $bitmap.Width
$finalHeight = $bitmap.Height
$bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
$graphics.Dispose()
$bitmap.Dispose()
"$path (${finalWidth}x${finalHeight}, окно $($rect.Left),$($rect.Top) ${width}x${height})"
