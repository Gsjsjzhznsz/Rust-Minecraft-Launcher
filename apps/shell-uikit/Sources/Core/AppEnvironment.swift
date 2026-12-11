import Foundation

final class AppEnvironment {
    static let shared = AppEnvironment()
    let client = CoreClient.shared

    private(set) var env: EnvInfo?
    private(set) var accounts: AccountsPayload?

    var hasAccount: Bool {
        accounts?.accounts.isEmpty == false
    }

    func bootstrap() throws {
        env = try client.initialize()
        accounts = try client.accounts()
    }

    func reloadAccounts() throws {
        accounts = try client.accounts()
    }
}
