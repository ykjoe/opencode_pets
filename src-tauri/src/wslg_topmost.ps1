param([string]$Mode = 'watch')

# In WSLg each Linux window is hosted by a Windows RAIL_WINDOW owned by msrdc.exe.
# Weston does not implement _NET_WM_STATE_ABOVE, so this script sets/clears
# WS_EX_TOPMOST on the pet window (and its popup menu) from the Windows side.
# Keep this file ASCII-only: Windows PowerShell 5.1 reads BOM-less scripts as ANSI.
Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
using System.Collections.Generic;

public class WslgTopMost {
    public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr hWnd, StringBuilder sb, int max);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hWnd, StringBuilder sb, int max);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);

    static readonly IntPtr HWND_TOPMOST = new IntPtr(-1);
    static readonly IntPtr HWND_NOTOPMOST = new IntPtr(-2);
    const uint SWP_NOMOVE = 0x0002;
    const uint SWP_NOSIZE = 0x0001;
    const uint SWP_NOACTIVATE = 0x0010;
    const uint SWP_NOOWNERZORDER = 0x0200;

    static bool IsPetTitle(string t) {
        return t == "OpenCode Pets" || t == "OpenCode Pets Menu"
            || t.StartsWith("OpenCode Pets (") || t.StartsWith("OpenCode Pets Menu (");
    }

    static bool IsMenuTitle(string t) {
        return t == "OpenCode Pets Menu" || t.StartsWith("OpenCode Pets Menu (");
    }

    public static int Apply(bool topmost) {
        var mains = new List<IntPtr>();
        var menus = new List<IntPtr>();
        EnumWindows((h, l) => {
            if (!IsWindowVisible(h)) return true;
            var cls = new StringBuilder(64);
            GetClassName(h, cls, cls.Capacity);
            if (cls.ToString() != "RAIL_WINDOW") return true;
            var sb = new StringBuilder(512);
            GetWindowText(h, sb, sb.Capacity);
            string t = sb.ToString();
            if (!IsPetTitle(t)) return true;
            if (IsMenuTitle(t)) menus.Add(h); else mains.Add(h);
            return true;
        }, IntPtr.Zero);
        IntPtr after = topmost ? HWND_TOPMOST : HWND_NOTOPMOST;
        foreach (var h in mains) {
            SetWindowPos(h, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        }
        // Menu windows must be raised last so they stay above the pet window.
        foreach (var h in menus) {
            SetWindowPos(h, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        }
        return mains.Count + menus.Count;
    }
}
"@

if ($Mode -eq 'watch') {
    $missing = 0
    while ($true) {
        $n = [WslgTopMost]::Apply($true)
        if ($n -gt 0) { $missing = 0 } else { $missing++ }
        if ($missing -ge 60) { break }
        Start-Sleep -Milliseconds 250
    }
} else {
    [void][WslgTopMost]::Apply($false)
}
