// Clicks somewhere on the screen, as a person would. For test-package.sh:
//
//   ./mouse <x> <y>

import CoreGraphics
import Foundation

let place = CGPoint(x: Double(CommandLine.arguments[1])!, y: Double(CommandLine.arguments[2])!)
for step in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
    let event = CGEvent(mouseEventSource: nil, mouseType: step, mouseCursorPosition: place, mouseButton: .left)
    event?.post(tap: .cghidEventTap)
    usleep(100_000)
}
print("clicked at \(place), \(CGPreflightPostEventAccess() ? "with" : "without") permission")
