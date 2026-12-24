import CoreGraphics
for window in CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]] {
    let layer = window["kCGWindowLayer"] as? Int ?? 0
    if layer != 25 && layer != 24 { print("  window:", window["kCGWindowOwnerName"] ?? "", "|", window["kCGWindowName"] ?? "", "| layer", layer, window["kCGWindowBounds"] ?? "") }
}
