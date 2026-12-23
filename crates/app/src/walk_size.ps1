$ErrorActionPreference = 'Stop'
# Gives the hidden windows of the process NEXIS_WALK_WINDOW a place and a size:
# Windows sets both only when one is shown, and GPUI cannot before that.
Add-Type -Namespace Walk -Name Win -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string kind, string title);
[DllImport("user32.dll")]
public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
[DllImport("user32.dll")]
public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint how);
'@
$window = [IntPtr]::Zero
$found = 0
while ($true) {
    $window = [Walk.Win]::FindWindowEx([IntPtr]::Zero, $window, 'Zed::Window', [NullString]::Value)
    if ($window -eq [IntPtr]::Zero) { break }
    $process = [uint32]0
    [void][Walk.Win]::GetWindowThreadProcessId($window, [ref]$process)
    if ($process -ne [uint32]$env:NEXIS_WALK_WINDOW) { continue }
    # Neither activated nor put before others.
    if (-not [Walk.Win]::SetWindowPos($window, [IntPtr]::Zero, 40, 40, 1600, 1000, 0x14)) { exit 2 }
    $found++
}
if ($found -eq 0) { exit 1 }
