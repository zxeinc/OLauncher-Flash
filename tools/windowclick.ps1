param(
    [int]$X = 0,
    [int]$Y = 0,
    [string]$ProcessName = "okruga"
)

# Без этого GetWindowRect/SetCursorPos работают в разных масштабах при DPI 125%.
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class ClickDpi {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[ClickDpi]::SetProcessDPIAware() | Out-Null

Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public struct WcPoint { public int X, Y; }
public struct WcRect { public int Left, Top, Right, Bottom; }
public class WindowClick {
    public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int max);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out WcRect rect);
    [DllImport("user32.dll")] public static extern bool ScreenToClient(IntPtr hWnd, ref WcPoint point);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, IntPtr extra);
    public static IntPtr Find(uint pid) {
        IntPtr found = IntPtr.Zero;
        long best = 0;
        EnumWindows((h, l) => {
            uint owner; GetWindowThreadProcessId(h, out owner);
            if (owner == pid && IsWindowVisible(h)) {
                var sb = new StringBuilder(512);
                GetWindowText(h, sb, 512);
                if (sb.Length > 0) {
                    WcRect r;
                    GetWindowRect(h, out r);
                    long area = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
                    if (area > best) { best = area; found = h; }
                }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
"@

$process = Get-Process $ProcessName -ErrorAction Stop | Select-Object -First 1
$hwnd = [WindowClick]::Find([uint32]$process.Id)
if ($hwnd -eq [IntPtr]::Zero) { throw "window not found" }

[WindowClick]::ShowWindow($hwnd, 9) | Out-Null
[WindowClick]::SetWindowPos($hwnd, [IntPtr](-1), 0, 0, 0, 0, 0x0003) | Out-Null
[WindowClick]::SetWindowPos($hwnd, [IntPtr](-2), 0, 0, 0, 0, 0x0003) | Out-Null
[WindowClick]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds 350

$rect = New-Object WcRect
[WindowClick]::GetWindowRect($hwnd, [ref]$rect) | Out-Null
$screenX = $rect.Left + $X
$screenY = $rect.Top + $Y
[WindowClick]::SetCursorPos($screenX, $screenY) | Out-Null
Start-Sleep -Milliseconds 200
[WindowClick]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
[WindowClick]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
