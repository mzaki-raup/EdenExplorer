param(
    [Parameter(Mandatory=$true)][int]$X,
    [Parameter(Mandatory=$true)][int]$Y,
    [ValidateSet("left", "right")][string]$Button = "left"
)

# Posts a single click at client coordinates (X, Y) - the origin is the
# window's own top-left, same frame as a screenshot.ps1 image. Reliable for
# plain single left/right clicks WITHOUT modifier keys.
#
# NOT reliable for: double-clicks (two calls to this script in a row do not
# reliably register as a double-click in egui - use send-keys.ps1 with
# {ENTER} on an already-selected row to "open" it instead), and clicks that
# need Ctrl/Shift/Alt held (PostMessage doesn't update the real OS modifier
# key state table, so egui sees the click but not the modifier - use
# send-keys.ps1's modifier syntax, or drag.ps1, for those).
#
# A right-click opens its menu only while the real mouse cursor is over the
# window: move it there first and put it back afterwards.
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class EdenClick {
  [DllImport("user32.dll")] public static extern IntPtr PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
  // Move, press and release are queued with nothing between them. The app
  // answers a move by asking Windows to report the pointer leaving, and with
  // the real cursor elsewhere that report is queued at once - a pause before
  // the press lets it in first, and the press then has no position to land
  // on. The first move is one pixel off because a move to the position seen
  // last is ignored, which lost a second click on the same spot.
  public static void Click(IntPtr hwnd, int x, int y, bool right) {
    PostMessage(hwnd, 0x0200, IntPtr.Zero, (IntPtr)((y << 16) | ((x + 1) & 0xFFFF)));
    IntPtr lp = (IntPtr)((y << 16) | (x & 0xFFFF));
    PostMessage(hwnd, 0x0200, IntPtr.Zero, lp);
    PostMessage(hwnd, right ? 0x0204u : 0x0201u, (IntPtr)(right ? 2 : 1), lp);
    PostMessage(hwnd, right ? 0x0205u : 0x0202u, IntPtr.Zero, lp);
  }
}
"@

$proc = Get-Process EdenExplorer -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -eq "EdenExplorer" } | Select-Object -First 1
if (-not $proc) { Write-Output "NOT FOUND: EdenExplorer is not running"; exit 1 }
$hwnd = $proc.MainWindowHandle
[EdenClick]::Click($hwnd, $X, $Y, $Button -eq "right")

Write-Output "posted $Button click at client $X,$Y"
