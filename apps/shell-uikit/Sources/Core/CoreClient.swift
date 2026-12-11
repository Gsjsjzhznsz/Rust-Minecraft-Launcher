import Foundation
import Darwin

enum CoreError: LocalizedError {
    case ffi(String)
    case decode(String)
    case invalidResponse
    case install(String)

    var errorDescription: String? {
        switch self {
        case .ffi(let s): return s
        case .decode(let s): return "数据解析失败：\(s)"
        case .invalidResponse: return "core 返回空响应"
        case .install(let s): return s
        }
    }
}

final class CoreClient {
    static let shared = CoreClient()
    private init() {}

    private func decode<T: Decodable>(_ ptr: UnsafeMutablePointer<CChar>?) throws -> T {
        guard let ptr else { throw CoreError.invalidResponse }
        defer { qz_uikit_free(ptr) }
        let data = Data(String(cString: UnsafePointer(ptr)).utf8)
        let env: APIResponse<T>
        do {
            env = try JSONDecoder().decode(APIResponse<T>.self, from: data)
        } catch {
            throw CoreError.decode(error.localizedDescription)
        }
        guard env.ok else { throw CoreError.ffi(env.error ?? "未知错误") }
        guard let value = env.data else { throw CoreError.invalidResponse }
        return value
    }

    func initialize() throws -> EnvInfo {
        try decode(qz_uikit_init())
    }

    func versions() throws -> VersionsPayload {
        try decode(qz_uikit_versions())
    }

    func accounts() throws -> AccountsPayload {
        try decode(qz_uikit_accounts())
    }

    func offlineLogin(name: String) throws -> AccountInfo {
        try name.withCString { try decode(qz_uikit_offline_login($0)) }
    }

    func selectAccount(uuid: String) throws -> AccountsPayload {
        try uuid.withCString { try decode(qz_uikit_select_account($0)) }
    }

    func instances() throws -> [InstanceInfo] {
        try decode(qz_uikit_instances())
    }

    func createInstance(name: String, mcVersion: String) throws -> InstanceInfo {
        try name.withCString { n in
            try mcVersion.withCString { v in
                try decode(qz_uikit_create_instance(n, v))
            }
        }
    }

    func settings() throws -> SettingsInfo {
        try decode(qz_uikit_settings())
    }

    func updateSettings(_ body: [String: Any]) throws -> SettingsInfo {
        let data = try JSONSerialization.data(withJSONObject: body)
        let json = String(data: data, encoding: .utf8) ?? "{}"
        return try json.withCString { try decode(qz_uikit_update_settings($0)) }
    }

    func logs() throws -> LogsPayload {
        try decode(qz_uikit_logs())
    }

    func readLog(name: String) throws -> LogDetail {
        try name.withCString { try decode(qz_uikit_read_log($0)) }
    }

    func launch(version: String, instanceID: String?) -> Result<LaunchResult, Error> {
        let ptr = version.withCString { v in
            (instanceID ?? "").withCString { i in
                qz_uikit_launch(v, i)
            }
        }
        do {
            return .success(try decode(ptr))
        } catch {
            return .failure(error)
        }
    }

    func install(version: String,
                 progress: @escaping (InstallProgress) -> Void,
                 completion: @escaping (Result<Void, Error>) -> Void) {
        let box = InstallBox(progress: progress, completion: completion)
        let ctx = Unmanaged.passRetained(box).toOpaque()
        let cb: qz_progress_cb = { ptr, ctx in
            guard let ptr, let ctx else { return }
            let box = Unmanaged<InstallBox>.fromOpaque(ctx).takeUnretainedValue()
            let data = Data(String(cString: ptr).utf8)
            guard let ev = try? JSONDecoder().decode(InstallProgress.self, from: data) else { return }
            box.handle(ev)
        }
        let rc = version.withCString { qz_uikit_install($0, cb, ctx) }
        if rc != 0 {
            Unmanaged<InstallBox>.fromOpaque(ctx).release()
            completion(.failure(CoreError.install("安装任务启动失败")))
        }
    }
}

private final class InstallBox {
    private let progress: (InstallProgress) -> Void
    private let completion: (Result<Void, Error>) -> Void
    private var finished = false

    init(progress: @escaping (InstallProgress) -> Void,
         completion: @escaping (Result<Void, Error>) -> Void) {
        self.progress = progress
        self.completion = completion
    }

    func handle(_ ev: InstallProgress) {
        if finished { return }
        if ev.done == true || ev.stage == "done" || ev.stage == "error" {
            finished = true
            let result: Result<Void, Error>
            if let err = ev.error {
                result = .failure(CoreError.install(err))
            } else {
                result = .success(())
            }
            DispatchQueue.main.async { [completion] in
                completion(result)
            }
            // The C side only holds one retained box; release it here.
            Unmanaged.passUnretained(self).release()
        } else {
            DispatchQueue.main.async { [progress] in
                progress(ev)
            }
        }
    }
}
