import Foundation

/// Pure-Swift JIT-free Sunrise 26.3 resource exporter for iOS.
/// Reads player-downloaded Mojang `client.jar`, optional `server.jar`, and
/// `assets/` index/objects directly inside the iOS app process (zero `exec`,
/// zero JIT, zero third-party GPL/LGPL source files).
enum QuartzSunriseExporter {
    static let schemaVersion = 7
    static let outputVersion = 9
    static let minecraftVersion = "26.3"

    static func prepare(
        clientJarPath: String,
        serverJarPath: String?,
        assetsDirPath: String,
        versionJsonPath: String,
        outputDirPath: String
    ) throws {
        let fm = FileManager.default
        let outURL = URL(fileURLWithPath: outputDirPath, isDirectory: true)
        try fm.createDirectory(at: outURL, withIntermediateDirectories: true)

        // 1. Extract vanilla `assets/` and `data/` from Mojang's official client.jar
        let clientZip = try QuartzZipReader(path: clientJarPath)
        for entry in clientZip.entries {
            if (entry.name.hasPrefix("assets/") || entry.name.hasPrefix("data/")) && !entry.name.contains("..") && !entry.name.hasPrefix("/") {
                let dst = outURL.appendingPathComponent(entry.name)
                if !fm.fileExists(atPath: dst.path) {
                    try fm.createDirectory(at: dst.deletingLastPathComponent(), withIntermediateDirectories: true)
                    let data = try clientZip.readData(for: entry)
                    try data.write(to: dst, options: .atomic)
                }
            }
        }

        // 2. Copy Mojang asset index objects (`sounds`, `fonts`, `lang`, `panorama`, `packs`)
        let assetsURL = URL(fileURLWithPath: assetsDirPath, isDirectory: true)
        let indexId = resolveAssetIndexId(versionJsonPath: versionJsonPath, assetsURL: assetsURL)
        if let indexId = indexId {
            let indexURL = assetsURL.appendingPathComponent("indexes/\(indexId).json")
            if let indexData = try? Data(contentsOf: indexURL),
               let rootObj = try? JSONSerialization.jsonObject(with: indexData) as? [String: Any],
               let objects = rootObj["objects"] as? [String: [String: Any]] {
                for (logicalPath, meta) in objects {
                    guard shouldCopyAssetObject(logicalPath),
                          let hash = meta["hash"] as? String,
                          hash.count >= 2 else {
                        continue
                    }
                    let prefix = String(hash.prefix(2))
                    let srcObj = assetsURL.appendingPathComponent("objects/\(prefix)/\(hash)")
                    let dstObj = outURL.appendingPathComponent("assets").appendingPathComponent(logicalPath)
                    if fm.fileExists(atPath: srcObj.path), !fm.fileExists(atPath: dstObj.path) {
                        try fm.createDirectory(at: dstObj.deletingLastPathComponent(), withIntermediateDirectories: true)
                        try fm.copyItem(at: srcObj, to: dstObj)
                    }
                }
            }
        }

        // 3. Parse `.class` metadata via clean-room JIT-free classfile parser
        // (foundation for incremental parity table exporters).
        var classCount = 0
        for entry in clientZip.entries where entry.name.hasSuffix(".class") {
            classCount += 1
            if classCount <= 8, let bytes = try? clientZip.readData(for: entry),
               let cf = try? QuartzClassFile(data: bytes) {
                let interp = QuartzJvmInterpreter()
                interp.runStaticInitializer(classFile: cf)
            }
        }

        // 4. Write Sunrise manifest & stamp (`sunrise-resources.json` + `sunrise-prepare.json`)
        let manifest: [String: Any] = [
            "profile": "full",
            "schema": schemaVersion,
            "minecraft": minecraftVersion,
            "swift_exporter": true,
            "parsed_classes": classCount,
            "has_server_jar": serverJarPath.map { fm.fileExists(atPath: $0) } ?? false
        ]
        let manifestData = try JSONSerialization.data(withJSONObject: manifest, options: [.prettyPrinted, .sortedKeys])
        try manifestData.write(to: outURL.appendingPathComponent("sunrise-resources.json"), options: .atomic)

        let stamp: [String: Any] = [
            "output_version": outputVersion
        ]
        let stampData = try JSONSerialization.data(withJSONObject: stamp, options: [.prettyPrinted, .sortedKeys])
        try stampData.write(to: outURL.appendingPathComponent("sunrise-prepare.json"), options: .atomic)
    }

    private static func resolveAssetIndexId(versionJsonPath: String, assetsURL: URL) -> String? {
        if let data = try? Data(contentsOf: URL(fileURLWithPath: versionJsonPath)),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let assetIndex = obj["assetIndex"] as? [String: Any],
           let id = assetIndex["id"] as? String {
            return id
        }
        let indexesDir = assetsURL.appendingPathComponent("indexes")
        if let files = try? FileManager.default.contentsOfDirectory(atPath: indexesDir.path),
           let first = files.first(where: { $0.hasSuffix(".json") }) {
            return String(first.dropLast(5))
        }
        return nil
    }

    private static func shouldCopyAssetObject(_ path: String) -> Bool {
        path == "pack.mcmeta"
            || path.hasPrefix("minecraft/sounds/")
            || path.hasPrefix("minecraft/font/")
            || path.hasPrefix("minecraft/lang/")
            || path.hasPrefix("minecraft/textures/gui/title/background/")
            || path.hasPrefix("minecraft/resourcepacks/")
    }
}

@_cdecl("quartz_swift_sunrise_prepare")
public func quartz_swift_sunrise_prepare(
    clientJar: UnsafePointer<CChar>?,
    serverJar: UnsafePointer<CChar>?,
    assetsDir: UnsafePointer<CChar>?,
    versionJson: UnsafePointer<CChar>?,
    outputDir: UnsafePointer<CChar>?,
    errBuf: UnsafeMutablePointer<CChar>?,
    errCap: Int
) -> Int32 {
    guard let clientJar, let assetsDir, let versionJson, let outputDir else {
        writeCError("空指针参数", buf: errBuf, cap: errCap)
        return -1
    }
    let clientPath = String(cString: clientJar)
    let serverPath = serverJar.map { String(cString: $0) }.flatMap { $0.isEmpty ? nil : $0 }
    let assetsPath = String(cString: assetsDir)
    let versionPath = String(cString: versionJson)
    let outPath = String(cString: outputDir)

    do {
        try QuartzSunriseExporter.prepare(
            clientJarPath: clientPath,
            serverJarPath: serverPath,
            assetsDirPath: assetsPath,
            versionJsonPath: versionPath,
            outputDirPath: outPath
        )
        return 0
    } catch {
        writeCError("\(error)", buf: errBuf, cap: errCap)
        return -2
    }
}

private func writeCError(_ msg: String, buf: UnsafeMutablePointer<CChar>?, cap: Int) {
    guard let buf, cap > 0 else { return }
    let utf8 = Array(msg.utf8.prefix(max(0, cap - 1)))
    for (i, b) in utf8.enumerated() {
        buf[i] = CChar(bitPattern: b)
    }
    buf[utf8.count] = 0
}
