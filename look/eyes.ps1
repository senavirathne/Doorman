# Runs on the desktop of a person, without a window of its own. Whenever somebody asks, it writes down what the taskbar and the
# windows of Doorman show: the kind, the name, the state and the place of each thing. Windows tells screen readers the same.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$folder = 'C:\Users\Public\eyes'
New-Item $folder -ItemType Directory -Force | Out-Null
$element = [Windows.Automation.AutomationElement]
$all = [Windows.Automation.Condition]::TrueCondition
$wanted = New-Object Windows.Automation.CacheRequest
$toggle = [Windows.Automation.TogglePattern]
foreach ($it in $element::NameProperty, $element::ControlTypeProperty, $element::BoundingRectangleProperty, $element::IsOffscreenProperty, $toggle::ToggleStateProperty) { $wanted.Add($it) }
Set-Content "$folder\ready" yes
while ($true) {
    Start-Sleep -Milliseconds 50
    if (-not (Test-Path "$folder\ask")) { continue }
    $lines = foreach ($window in $element::RootElement.FindAll('Children', $all)) {
        $class = $window.Current.ClassName
        if ($class -notin 'Doorman', 'Shell_TrayWnd', 'TopLevelWindowForOverflowXamlIsland', 'Windows.UI.Core.CoreWindow', 'XamlExplorerHostIslandWindow') { continue }
        "== $class`t$($window.Current.Name)`t$($window.Current.BoundingRectangle)"
        $using = $wanted.Activate()
        try { $things = $window.FindAll('Descendants', $all) } catch { "failed: $_"; continue } finally { $using.Dispose() }
        foreach ($thing in $things) {
            $place, $name = $thing.Cached.BoundingRectangle, ($thing.Cached.Name -replace '\s+', ' ')
            if ($thing.Cached.IsOffscreen -or $place.IsEmpty -or -not $name) { continue }
            $kind = $thing.Cached.ControlType.ProgrammaticName -replace 'ControlType\.', ''
            $state = $thing.GetCachedPropertyValue($toggle::ToggleStateProperty)
            '{0}|{1}|{2}|{3}|{4}|{5}|{6}' -f $kind, $state, [int]$place.X, [int]$place.Y, [int]$place.Width, [int]$place.Height, $name
        }
    }
    [IO.File]::WriteAllLines("$folder\answer.txt", [string[]]@($lines))
    Remove-Item "$folder\ask"
}
