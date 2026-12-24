// windows: lists what is on the screen. windows quit <process>: asks an app to quit, as any program can.
import AppKit
if CommandLine.arguments.count > 2 {
    let app = NSRunningApplication(processIdentifier: pid_t(CommandLine.arguments[2])!)
    print("  asked to quit:", app?.terminate() ?? false, app?.localizedName ?? "no app")
    exit(0)
}
for window in CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]] {
    let (layer, bounds) = (window["kCGWindowLayer"] as? Int ?? 0, window["kCGWindowBounds"] as? [String: Int] ?? [:])
    if (0...24).contains(layer) && layer != 20 || layer == 1000 {
        print("  window:", window["kCGWindowOwnerName"] ?? "", "|", window["kCGWindowName"] ?? "", "| layer", layer, "|", bounds["Width"] ?? 0, "x", bounds["Height"] ?? 0)
    }
}
