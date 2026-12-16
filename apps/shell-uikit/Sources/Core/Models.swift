import Foundation

struct APIResponse<T: Decodable>: Decodable {
    let ok: Bool
    let data: T?
    let error: String?
}

struct EnvInfo: Decodable {
    let gameDir: String
    let root: String
    let storageMode: String
    let jre17: String?
}

struct VersionInfo: Decodable, Hashable {
    let id: String
    let type: String
}

struct VersionsPayload: Decodable {
    let latest: Latest
    let versions: [VersionInfo]

    struct Latest: Decodable {
        let release: String
        let snapshot: String
    }
}

struct InstanceInfo: Decodable, Hashable {
    let id: String
    let name: String
    let mcVersion: String
    let memoryMb: Int
    let javaMajor: Int
    let createdAt: String
}

struct AccountInfo: Decodable, Hashable {
    let kind: String
    let username: String
    let uuid: String
    let selected: Bool
}

struct AccountsPayload: Decodable {
    let selected: String?
    let accounts: [AccountInfo]
}

struct SettingsInfo: Decodable {
    let memoryMb: Int
    let downloadThreads: Int
    let versionIsolation: Bool
    let skipIntegrityCheck: Bool?
    let extraJvmArgs: [String]
    let selectedInstance: String?
    let azureConfigured: Bool
    let gameDir: String
    let freeBytes: Int64?
}

struct LogEntry: Decodable {
    let name: String
    let size: Int64
    let modified: UInt64
}

struct LogsPayload: Decodable {
    let logs: [LogEntry]
}

struct LogDetail: Decodable {
    let name: String
    let text: String
}

struct InstallProgress: Decodable {
    let stage: String
    let current: Int64?
    let total: Int64?
    let percent: Double?
    let file: String?
    let done: Bool?
    let error: String?
}

struct LaunchResult: Decodable {
    let started: Bool?
    let rc: Int?
    let log: String?
}

struct StopResult: Decodable {
    let stopped: Bool?
    let reason: String?
}
