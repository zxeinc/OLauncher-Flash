param(
    [int]$Vk = 9,
    [int]$Times = 1,
    [string]$Keys = "",
    [string]$ProcessName = "okruga"
)

Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public struct KeyRect { public int Left, Top, Right, Bottom; }
public class KeyWindow {
    public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int max);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out KeyRect rect);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    public static IntPtr Find(uint pid) {
        IntPtr found = IntPtr.Zero;
        long best = 0;
        EnumWindows((h, l) => {
            uint owner; GetWindowThreadProcessId(h, out owner);
            if (owner == pid && IsWindowVisible(h)) {
                var sb = new StringBuilder(512);
                GetWindowText(h, sb, 512);
                if (sb.Length > 0) {
                    KeyRect r;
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
$hwnd = [KeyWindow]::Find([uint32]$process.Id)
if ($hwnd -eq [IntPtr]::Zero) { throw "window not found" }
[KeyWindow]::ShowWindow($hwnd, 9) | Out-Null
[KeyWindow]::SetWindowPos($hwnd, [IntPtr](-1), 0, 0, 0, 0, 0x0003) | Out-Null
[KeyWindow]::SetWindowPos($hwnd, [IntPtr](-2), 0, 0, 0, 0, 0x0003) | Out-Null
[KeyWindow]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds 350
if ($Keys -ne "") {
    Add-Type -AssemblyName System.Windows.Forms
    [System.Windows.Forms.SendKeys]::SendWait($Keys)
} else {
    for ($i = 0; $i -lt $Times; $i++) {
        [KeyWindow]::PostMessage($hwnd, 0x0100, [IntPtr]$Vk, [IntPtr]0x000F0001) | Out-Null
        Start-Sleep -Milliseconds 80
        [KeyWindow]::PostMessage($hwnd, 0x0101, [IntPtr]$Vk, [IntPtr]0xC00F0001) | Out-Null
        Start-Sleep -Milliseconds 120
    }
}
