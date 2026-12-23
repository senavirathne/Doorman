// Finds something in Doorman's window or menu by its label, and does something with it. For test-package.sh, because
// AppleScript takes many seconds for a page, and the page changes meanwhile:
//
//   ./ui <process> window|menu <label> [press|focus|show|click]
//   ./ui <process> door
//
// The menu is what opens below the door. A label with a star at its end is the start or the middle of a text. "click"
// uses the mouse, because WebKit lets no program press what opens a row. Without a label, it clicks the door.

import AppKit
import ApplicationServices

func fail(_ reason: String) -> Never {
    print(reason)
    exit(1)
}

func value(_ element: AXUIElement, _ attribute: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success ? value : nil
}

func text(_ element: AXUIElement, _ attribute: String) -> String {
    value(element, attribute) as? String ?? ""
}

func elements(_ element: AXUIElement, _ attribute: String) -> [AXUIElement] {
    value(element, attribute) as? [AXUIElement] ?? []
}

func frame(_ element: AXUIElement) -> CGRect {
    var (origin, size) = (CGPoint.zero, CGSize.zero)
    if let place = value(element, "AXPosition"), let extent = value(element, "AXSize") {
        AXValueGetValue(place as! AXValue, .cgPoint, &origin)
        AXValueGetValue(extent as! AXValue, .cgSize, &size)
    }
    return CGRect(origin: origin, size: size)
}

/// In the middle, as a person would.
func click(_ element: AXUIElement) {
    let (area, permission) = (frame(element), CGPreflightPostEventAccess() ? "with" : "without")
    let place = CGPoint(x: area.midX.rounded(), y: area.midY.rounded())
    for step in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        let event = CGEvent(mouseEventSource: nil, mouseType: step, mouseCursorPosition: place, mouseButton: .left)
        event?.post(tap: .cghidEventTap)
        usleep(100_000)
    }
    print("clicked at \(place), \(permission) permission")
}

let arguments = CommandLine.arguments
guard arguments.count > 2, let process = pid_t(arguments[1]) else { fail("Which process, and what?") }
let app = AXUIElementCreateApplication(process)
AXUIElementSetMessagingTimeout(AXUIElementCreateSystemWide(), 3)

func root(_ name: String) -> AXUIElement? {
    if name == "window" { return elements(app, "AXWindows").first { text($0, "AXTitle") == "Doorman" } }
    guard let bar = value(app, "AXExtrasMenuBar") else { return nil }
    let items = elements(bar as! AXUIElement, "AXChildren")
    let wanted = name == "door" ? "AXMenuBarItem" : "AXPopover"
    return (items + items.flatMap { elements($0, "AXChildren") }).first { text($0, "AXRole") == wanted }
}

guard let root = root(arguments[2]) else {
    fail("there is no \(arguments[2]), \(AXIsProcessTrusted() ? "with" : "without") permission")
}
guard arguments.count > 3 else {
    click(root)
    exit(0)
}
let (label, action) = (arguments[3], arguments.count > 4 ? arguments[4] : nil)
let part = label.hasSuffix("*") ? String(label.dropLast()) : nil

func isWanted(_ element: AXUIElement, _ labels: [String]) -> Bool {
    guard let part else { return labels.contains(label) }
    return (labels + [text(element, "AXValue")]).contains { $0.contains(part) }
}

// In the order of the page.
var (waiting, seen) = ([root], [String]())
while let element = waiting.popLast() {
    let (role, labels) = (text(element, "AXRole"), ["AXTitle", "AXDescription"].map { text(element, $0) })
    // A text can have the same name as the control next to it.
    if isWanted(element, labels), action == nil || !["AXStaticText", "AXGroup"].contains(role) {
        print("\(label): \(role)")
        switch action {
        case "press": AXUIElementPerformAction(element, "AXPress" as CFString)
        case "focus": AXUIElementSetAttributeValue(element, "AXFocused" as CFString, kCFBooleanTrue)
        case "show": AXUIElementPerformAction(element, "AXScrollToVisible" as CFString)
        case "click": click(element)
        default: break
        }
        exit(0)
    }
    seen.append(contentsOf: labels.filter { !$0.isEmpty })
    waiting.append(contentsOf: elements(element, "AXChildren").reversed())
}
fail("there is no \(label), only: \(seen.joined(separator: " | ").prefix(700))")
