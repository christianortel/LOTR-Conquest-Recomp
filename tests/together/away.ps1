# away.ps1 <folder of the game's copy> <away|back|busy> : minimizes the window of the game that runs there, or
# puts it back where it was, or holds the game up for ten seconds like a PC that has too much to do.
# The windows of a test run are transparent and stay so, and the window in
# front keeps the keyboard.
param([string]$folder, [string]$what)
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class Away {
    delegate bool Each(IntPtr w, IntPtr p);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each e, IntPtr p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint process);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr w);
    [DllImport("user32.dll")] static extern bool ShowWindowAsync(IntPtr w, int how);
    [DllImport("user32.dll")] static extern bool GetLayeredWindowAttributes(IntPtr w, out uint key, out byte alpha, out uint flags);
    [DllImport("ntdll.dll")] static extern int NtSuspendProcess(IntPtr process);
    [DllImport("ntdll.dll")] static extern int NtResumeProcess(IntPtr process);
    public static string Busy(IntPtr process) {
        var until = DateTime.Now.AddSeconds(10);
        while (DateTime.Now < until) {
            NtSuspendProcess(process);
            try { System.Threading.Thread.Sleep(90); } finally { NtResumeProcess(process); }
            System.Threading.Thread.Sleep(30);
        }
        return "was held up";
    }
    // SW_SHOWMINNOACTIVE and SW_SHOWNOACTIVATE
    public static string Do(uint process, bool away) {
        string said = "no window";
        EnumWindows((w, p) => {
            uint owner, key, flags; byte alpha;
            GetWindowThreadProcessId(w, out owner);
            if (owner != process || !IsWindowVisible(w)) return true;
            // Only one that is transparent: nobody may see what happens here.
            if (!GetLayeredWindowAttributes(w, out key, out alpha, out flags) || alpha != 0) return true;
            ShowWindowAsync(w, away ? 7 : 4);
            System.Threading.Thread.Sleep(300);
            said = IsIconic(w) ? "minimized" : "open";
            return true;
        }, IntPtr.Zero);
        return said;
    }
}
'@
$folder = (Resolve-Path -LiteralPath $folder).Path
# The game is two programs of this name; one of them has the window.
$said = 'no game'
foreach ($game in Get-Process conquest -ErrorAction SilentlyContinue) {
    if (-not $game.Path -or -not $game.Path.StartsWith("$folder\", 'OrdinalIgnoreCase')) { continue }
    if ($what -eq 'busy') { $now = if ($game.WorkingSet64 -gt 100MB) { [Away]::Busy($game.Handle) } else { 'no window' } }
    else { $now = [Away]::Do($game.Id, $what -eq 'away') }
    if ($said -eq 'no game' -or $now -ne 'no window') { $said = $now }
}
$said
