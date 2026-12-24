// look <process> [press <title>]: the texts and buttons in an app's windows, and a click on one of them.
import AppKit
import ApplicationServices
let (name, arguments) = (CommandLine.arguments[1], CommandLine.arguments)
let process = pid_t(name) ?? NSWorkspace.shared.runningApplications.first { $0.localizedName == name || $0.executableURL?.lastPathComponent == name }?.processIdentifier
guard let process else { print("  no \(name) runs"); exit(1) }
let app = AXUIElementCreateApplication(process)
func value(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}
let wanted = arguments.count > 3 ? arguments[3] : nil
var (waiting, seen) = (((value(app, "AXWindows") as? [AXUIElement]) ?? []).reversed() as [AXUIElement], [String]())
while let element = waiting.popLast(), seen.count < 400 {
    let role = (value(element, "AXRole") as? String ?? "?").replacingOccurrences(of: "AX", with: "")
    let texts = ["AXTitle", "AXDescription", "AXValue", "AXIdentifier"].compactMap { value(element, $0) as? String }.filter { !$0.isEmpty }
    if !texts.isEmpty { seen.append("\(role) \(texts.map { "“\($0.prefix(220))”" }.joined(separator: " "))") }
    if let wanted, role != "StaticText", texts.contains(where: { $0 == wanted || $0.hasPrefix(wanted) }) {
        AXUIElementPerformAction(element, "AXScrollToVisible" as CFString); usleep(300_000)
        print("  pressed \(role) \(texts[0]):", AXUIElementPerformAction(element, "AXPress" as CFString).rawValue); exit(0)
    }
    waiting += ((value(element, "AXChildren") as? [AXUIElement]) ?? []).reversed()
}
if wanted != nil { print("  there is no \(wanted!) in \(name)"); exit(1) }
print(seen.map { "  " + $0 }.joined(separator: "\n"))
