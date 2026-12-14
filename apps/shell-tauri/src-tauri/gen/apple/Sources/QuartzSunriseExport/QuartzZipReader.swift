import Foundation
import Compression

/// Clean-room pure-Swift ZIP reader backed by Apple's `Compression` framework.
/// Zero external SwiftPM dependencies, zero JIT, iOS 14+ compatible.
final class QuartzZipReader {
    struct Entry {
        let name: String
        let compressionMethod: UInt16
        let compressedSize: UInt32
        let uncompressedSize: UInt32
        let localHeaderOffset: UInt32
    }

    enum ZipError: Error, CustomStringConvertible {
        case cannotOpen(String)
        case invalidArchive(String)
        case unsupportedCompression(UInt16, String)
        case decompressionFailed(String)

        var description: String {
            switch self {
            case .cannotOpen(let m): return "无法打开 ZIP：\(m)"
            case .invalidArchive(let m): return "无效 ZIP 归档：\(m)"
            case .unsupportedCompression(let m, let name): return "不支持的压缩算法 \(m)（\(name)）"
            case .decompressionFailed(let name): return "解压失败：\(name)"
            }
        }
    }

    private let fileHandle: FileHandle
    private let fileSize: UInt64
    private(set) var entries: [Entry] = []
    private var entryIndex: [String: Int] = [:]

    init(path: String) throws {
        let url = URL(fileURLWithPath: path)
        guard let fh = try? FileHandle(forReadingFrom: url) else {
            throw ZipError.cannotOpen(path)
        }
        self.fileHandle = fh
        let size = (try? fh.seekToEnd()) ?? 0
        self.fileSize = size
        try parseCentralDirectory()
    }

    deinit {
        try? fileHandle.close()
    }

    func entry(named name: String) -> Entry? {
        guard let idx = entryIndex[name] else { return nil }
        return entries[idx]
    }

    func readData(for entry: Entry) throws -> Data {
        try fileHandle.seek(toOffset: UInt64(entry.localHeaderOffset))
        let lfh = try readExact(count: 30)
        guard lfh.count == 30, readU32(lfh, 0) == 0x04034B50 else {
            throw ZipError.invalidArchive("LocalFileHeader 签名错误：\(entry.name)")
        }
        let nameLen = Int(readU16(lfh, 26))
        let extraLen = Int(readU16(lfh, 28))
        let dataOffset = UInt64(entry.localHeaderOffset) + 30 + UInt64(nameLen + extraLen)
        try fileHandle.seek(toOffset: dataOffset)
        let compressed = try readExact(count: Int(entry.compressedSize))

        switch entry.compressionMethod {
        case 0:
            return compressed
        case 8:
            if entry.uncompressedSize == 0 {
                return Data()
            }
            let outCap = Int(entry.uncompressedSize)
            var outBuf = Data(count: outCap)
            let decodedCount: Int = compressed.withUnsafeBytes { srcPtr in
                guard let srcBase = srcPtr.bindMemory(to: UInt8.self).baseAddress else { return 0 }
                return outBuf.withUnsafeMutableBytes { dstPtr in
                    guard let dstBase = dstPtr.bindMemory(to: UInt8.self).baseAddress else { return 0 }
                    return compression_decode_buffer(
                        dstBase,
                        outCap,
                        srcBase,
                        compressed.count,
                        nil,
                        COMPRESSION_ZLIB
                    )
                }
            }
            guard decodedCount == outCap else {
                throw ZipError.decompressionFailed(entry.name)
            }
            return outBuf
        default:
            throw ZipError.unsupportedCompression(entry.compressionMethod, entry.name)
        }
    }

    private func parseCentralDirectory() throws {
        guard fileSize >= 22 else {
            throw ZipError.invalidArchive("文件过小")
        }
        let tailLen = min(fileSize, 65557)
        let tailOffset = fileSize - tailLen
        try fileHandle.seek(toOffset: tailOffset)
        let tail = try readExact(count: Int(tailLen))

        var eocdPos: Int? = nil
        if tail.count >= 22 {
            var i = tail.count - 22
            while i >= 0 {
                if readU32(tail, i) == 0x06054B50 {
                    let commentLen = Int(readU16(tail, i + 20))
                    if i + 22 + commentLen == tail.count {
                        eocdPos = i
                        break
                    }
                }
                if i == 0 { break }
                i -= 1
            }
        }
        guard let eocd = eocdPos else {
            throw ZipError.invalidArchive("未找到 EOCD")
        }

        let cdCount = Int(readU16(tail, eocd + 10))
        let cdSize = Int(readU32(tail, eocd + 12))
        let cdOffset = UInt64(readU32(tail, eocd + 16))
        try fileHandle.seek(toOffset: cdOffset)
        let cdData = try readExact(count: cdSize)

        var cursor = 0
        entries.reserveCapacity(cdCount)
        while cursor + 46 <= cdData.count {
            guard readU32(cdData, cursor) == 0x02014B50 else { break }
            let method = readU16(cdData, cursor + 10)
            let compSize = readU32(cdData, cursor + 20)
            let uncompSize = readU32(cdData, cursor + 24)
            let nameLen = Int(readU16(cdData, cursor + 28))
            let extraLen = Int(readU16(cdData, cursor + 30))
            let commentLen = Int(readU16(cdData, cursor + 32))
            let lfhOffset = readU32(cdData, cursor + 42)
            let nameStart = cursor + 46
            let nameEnd = nameStart + nameLen
            guard nameEnd <= cdData.count else { break }
            let name = String(data: cdData.subdata(in: nameStart..<nameEnd), encoding: .utf8) ?? ""
            if !name.hasSuffix("/") {
                let idx = entries.count
                entries.append(Entry(
                    name: name,
                    compressionMethod: method,
                    compressedSize: compSize,
                    uncompressedSize: uncompSize,
                    localHeaderOffset: lfhOffset
                ))
                entryIndex[name] = idx
            }
            cursor = nameEnd + extraLen + commentLen
        }
    }

    private func readExact(count: Int) throws -> Data {
        if count == 0 { return Data() }
        let data = try fileHandle.read(upToCount: count) ?? Data()
        return data
    }

    private func readU16(_ d: Data, _ o: Int) -> UInt16 {
        UInt16(d[o]) | (UInt16(d[o + 1]) << 8)
    }

    private func readU32(_ d: Data, _ o: Int) -> UInt32 {
        UInt32(d[o])
            | (UInt32(d[o + 1]) << 8)
            | (UInt32(d[o + 2]) << 16)
            | (UInt32(d[o + 3]) << 24)
    }
}
