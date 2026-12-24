// approve <policy>: asks with the text from the standard input, and says how that ended.
import Foundation
import LocalAuthentication

let context = LAContext()
let policy = LAPolicy(rawValue: Int(CommandLine.arguments[1])!)!
var problem: NSError?
print("uid \(getuid()), euid \(geteuid()), can ask: \(context.canEvaluatePolicy(policy, error: &problem)), \(problem?.localizedDescription ?? "no problem"), biometry \(context.biometryType.rawValue)")
fflush(stdout)
let text = String(data: FileHandle.standardInput.readDataToEndOfFile(), encoding: .utf8)!
context.evaluatePolicy(policy, localizedReason: text) { isApproved, error in
    print("approved: \(isApproved), \(error.map { "\(($0 as NSError).code) \($0.localizedDescription)" } ?? "no error")")
    exit(isApproved ? 0 : 1)
}
dispatchMain()
