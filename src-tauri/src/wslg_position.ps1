param(
  [string]$Mode = 'corner',
  [int]$X = 0,
  [int]$Y = 0,
  [int]$Margin = 24
)

# In WSLg each Linux Wayland window is hosted by a Windows RAIL_WINDOW owned by msrdc.exe.
# Wayland clients cannot set their own top-level position, so this helper queries/moves the
# Windows-side RAIL_WINDOW of the pet and clamps it into the monitor work area.
# Keep this file ASCII-only: Windows PowerShell 5.1 reads BOM-less scripts as ANSI.
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;

public class WslgWindowPos {
    public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr hWnd, StringBuilder sb, int max);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hWnd, StringBuilder sb, int max);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    const uint SWP_NOSIZE = 0x0001;
    const uint SWP_NOZORDER = 0x0004;
    const uint SWP_NOACTIVATE = 0x0010;

    public static IntPtr FindPet() {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            if (!IsWindowVisible(h)) return true;
            var cls = new StringBuilder(64);
            GetClassName(h, cls, cls.Capacity);
            if (cls.ToString() != "RAIL_WINDOW") return true;
            var sb = new StringBuilder(512);
            GetWindowText(h, sb, sb.Capacity);
            string t = sb.ToString();
            // Match only the main pet window, never the popup menu.
            if (t == "OpenCode Pets" || t.StartsWith("OpenCode Pets (")) { found = h; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static int[] Rect(IntPtr h) {
        RECT r;
        if (!GetWindowRect(h, out r)) return null;
        return new int[] { r.L, r.T, r.R - r.L, r.B - r.T };
    }

    public static bool Move(IntPtr h, int x, int y) {
        return SetWindowPos(h, IntPtr.Zero, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}
"@

$pet = [WslgWindowPos]::FindPet()
if ($pet -eq [IntPtr]::Zero) { exit 1 }
$rect = [WslgWindowPos]::Rect($pet)
if ($null -eq $rect) { exit 2 }
$w = $rect[2]
$h = $rect[3]

if ($Mode -eq 'get') {
    Write-Output ("$($rect[0]),$($rect[1]),$w,$h")
    exit 0
}

if ($Mode -eq 'corner') {
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen
} else {
    $probe = New-Object System.Drawing.Point(($X + [int]($w / 2)), ($Y + [int]($h / 2)))
    $screen = [System.Windows.Forms.Screen]::FromPoint($probe)
    if ($null -eq $screen) { $screen = [System.Windows.Forms.Screen]::PrimaryScreen }
}
$wa = $screen.WorkingArea

if ($Mode -eq 'corner') {
    $X = $wa.Right - $w - $Margin
    $Y = $wa.Bottom - $h - $Margin
}
# Clamp into the work area so the pet never hides behind the taskbar or leaves the screen.
if ($w -ge $wa.Width) { $X = $wa.Left } else { $X = [Math]::Max($wa.Left, [Math]::Min($X, $wa.Right - $w)) }
if ($h -ge $wa.Height) { $Y = $wa.Top } else { $Y = [Math]::Max($wa.Top, [Math]::Min($Y, $wa.Bottom - $h)) }

if ([WslgWindowPos]::Move($pet, $X, $Y)) {
    Write-Output ("$X,$Y,$w,$h")
} else {
    exit 3
}
