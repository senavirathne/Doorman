# Runs on the desktop of a person, without a window of its own. Whenever somebody asks, it writes down what the taskbar, the
# windows of Doorman and dialogs show: the kind, the state, the place and the name of each thing. Windows tells screen readers the
# same.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class Dialogs {
    delegate bool Each(IntPtr window, IntPtr data);
    struct Place { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr window, Each each, IntPtr data);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Place place);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int length);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int InternalGetWindowText(IntPtr window, StringBuilder text, int length);
    static string Line(IntPtr window, string kind) {
        var text = new StringBuilder(500); InternalGetWindowText(window, text, 500); Place place; GetWindowRect(window, out place);
        return kind + "||" + place.Left + "|" + place.Top + "|" + (place.Right - place.Left) + "|" + (place.Bottom - place.Top) + "|" + text;
    }
    static string Class(IntPtr window) { var name = new StringBuilder(100); GetClassName(window, name, 100); return name.ToString(); }
    // Dialogs of a program with more rights than this one. Windows only says where their windows are.
    public static string[] All() {
        var lines = new List<string>();
        EnumWindows((window, _) => {
            string name = Class(window);
            if (!IsWindowVisible(window) || (name != "#32770" && name != "Credential Dialog Xaml Host")) return true;
            lines.Add("== " + name); lines.Add(Line(window, "Dialog"));
            EnumChildWindows(window, (child, __) => { if (IsWindowVisible(child) && Class(child) == "Button") lines.Add(Line(child, "Button")); return true; }, IntPtr.Zero);
            return true;
        }, IntPtr.Zero);
        return lines.ToArray();
    }
}
'@
$folder = 'C:\Users\Public\eyes'
New-Item $folder -ItemType Directory -Force | Out-Null
$element = [Windows.Automation.AutomationElement]
$all = [Windows.Automation.Condition]::TrueCondition
$toggle = [Windows.Automation.TogglePattern]
$wanted = New-Object Windows.Automation.CacheRequest
foreach ($it in $element::NameProperty, $element::ControlTypeProperty, $element::BoundingRectangleProperty, $element::IsOffscreenProperty, $toggle::ToggleStateProperty) { $wanted.Add($it) }
$interesting = 'Doorman', 'Shell_TrayWnd', 'TopLevelWindowForOverflowXamlIsland', 'Windows.UI.Core.CoreWindow'
Set-Content "$folder\ready" yes
while ($true) {
    Start-Sleep -Milliseconds 50
    if (-not (Test-Path "$folder\ask")) { continue }
    $lines = [Collections.Generic.List[string]]::new()
    foreach ($window in $element::RootElement.FindAll('Children', $all)) {
        if ($window.Current.ClassName -notin $interesting) { continue }
        $lines.Add("== $($window.Current.ClassName) $($window.Current.Name)")
        $using = $wanted.Activate()
        try { $things = $window.FindAll('Descendants', $all) } catch { $lines.Add("failed: $_"); continue } finally { $using.Dispose() }
        foreach ($thing in $things) {
            $place, $name = $thing.Cached.BoundingRectangle, ($thing.Cached.Name -replace '\s+', ' ')
            if ($thing.Cached.IsOffscreen -or $place.IsEmpty -or -not $name) { continue }
            $kind = $thing.Cached.ControlType.ProgrammaticName -replace 'ControlType\.', ''
            $state = $thing.GetCachedPropertyValue($toggle::ToggleStateProperty, $true)
            if ($state -isnot [Windows.Automation.ToggleState]) { $state = '' }
            $lines.Add(('{0}|{1}|{2}|{3}|{4}|{5}|{6}' -f $kind, $state, [int]$place.X, [int]$place.Y, [int]$place.Width, [int]$place.Height, $name))
        }
    }
    $lines.AddRange([Dialogs]::All())
    [IO.File]::WriteAllLines("$folder\answer.txt", $lines)
    Remove-Item "$folder\ask"
}
