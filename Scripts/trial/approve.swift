// Doorman <user>: asks this user with the text from the standard input. Started by root in the user's session.
import Foundation
import LocalAuthentication
import Security

func isAllowedWithoutAsking() -> Int32 {
    var reference: AuthorizationRef?
    AuthorizationCreate(nil, nil, [], &reference)
    return "com.local.doorman.change".withCString { name in
        var item = AuthorizationItem(name: name, valueLength: 0, value: nil, flags: 0)
        return withUnsafeMutablePointer(to: &item) { items in
            var rights = AuthorizationRights(count: 1, items: items)
            return AuthorizationCopyRights(reference!, &rights, nil, [.extendRights], nil)
        }
    }
}
print("without asking: \(isAllowedWithoutAsking()) as \(geteuid())")
if CommandLine.arguments.count < 2 { exit(0) }
let user = getpwuid(uid_t(CommandLine.arguments[1])!)!.pointee
print("drops root: \(initgroups(user.pw_name, Int32(user.pw_gid))) \(setgid(user.pw_gid)) \(setuid(user.pw_uid)), and can't go back: \(setuid(0))")
setenv("HOME", user.pw_dir, 1)
let context = LAContext()
var problem: NSError?
print("uid \(getuid()) \(geteuid()), can ask: \(context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &problem)) \(problem?.localizedDescription ?? ""), biometrics: \(context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &problem)) \(problem?.code ?? 0)")
fflush(stdout)
let text = String(data: FileHandle.standardInput.readDataToEndOfFile(), encoding: .utf8)!
context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: text) { isApproved, error in
    print("approved: \(isApproved) \(error.map { "\(($0 as NSError).code) \($0.localizedDescription)" } ?? "")")
    exit(isApproved ? 0 : 1)
}
dispatchMain()
