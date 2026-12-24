// look <process> [press]: what macOS tells other programs about an app's windows, and presses "Continue…".
import AppKit
import ApplicationServices
let process = pid_t(CommandLine.arguments[1])!
let app = AXUIElementCreateApplication(process)
func value(_ element: AXUIElement, _ name: String) -> (Int32, CFTypeRef?) {
    var value: CFTypeRef?
    return (AXUIElementCopyAttributeValue(element, name as CFString, &value).rawValue, value)
}
if let running = NSRunningApplication(processIdentifier: process) {
    print("  app:", running.localizedName ?? "-", "active", running.isActive, "launched", running.isFinishedLaunching, "policy", running.activationPolicy.rawValue)
} else { print("  macOS knows no app with this number") }
for name in ["AXRole", "AXTitle", "AXFrontmost", "AXWindows", "AXChildren", "AXFocusedWindow", "AXMainWindow"] {
    let (error, found) = value(app, name)
    print("  \(name):", error == 0 ? "\((found as? [AnyObject]).map { "\($0.count) entries" } ?? "\(found!)".prefix(60).description)" : "error \(error)")
}
for window in CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]] where window["kCGWindowOwnerPID"] as? Int32 == process {
    print("  on the screen: layer", window["kCGWindowLayer"] ?? "", window["kCGWindowBounds"] ?? "")
}
var waiting = (value(app, "AXWindows").1 as? [AXUIElement]) ?? []
while let element = waiting.popLast() {
    if (value(element, "AXTitle").1 as? String) == "Continue…", (value(element, "AXRole").1 as? String) == "AXButton" {
        print("  found the button"); if CommandLine.arguments.count > 2 { print("  pressed:", AXUIElementPerformAction(element, "AXPress" as CFString).rawValue) }
    }
    waiting += (value(element, "AXChildren").1 as? [AXUIElement]) ?? []
}
