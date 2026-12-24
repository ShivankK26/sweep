import Foundation

/// The XPC interface between the app and the privileged helper.
///
/// Placeholder: the six planned jobs in helper/README.md get one typed method
/// each, once the signature checks on both ends exist. There must never be a
/// method that takes a command to run.
@objc protocol SweepHelperProtocol {
    func version(reply: @escaping @Sendable (String) -> Void)
}
