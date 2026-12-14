import Foundation

/// Clean-room JVM `.class` binary parser & minimal JIT-free stack interpreter
/// written from the public JVM Specification (no third-party GPL/LGPL code).
struct QuartzClassFile {
    enum Constant {
        case empty
        case utf8(String)
        case int(Int32)
        case float(Float)
        case long(Int64)
        case double(Double)
        case classRef(UInt16)
        case stringRef(UInt16)
        case memberRef(tag: UInt8, classIndex: UInt16, nameAndTypeIndex: UInt16)
        case nameAndType(nameIndex: UInt16, descriptorIndex: UInt16)
        case methodHandle(kind: UInt8, index: UInt16)
        case methodType(UInt16)
        case dynamic(tag: UInt8, bootstrapIndex: UInt16, nameAndTypeIndex: UInt16)
        case moduleOrPackage(UInt16)
    }

    struct FieldInfo {
        let accessFlags: UInt16
        let name: String
        let descriptor: String
        let constantValue: JvmValue?
    }

    struct MethodInfo {
        let accessFlags: UInt16
        let name: String
        let descriptor: String
        let maxStack: UInt16
        let maxLocals: UInt16
        let code: Data?
    }

    let majorVersion: UInt16
    let minorVersion: UInt16
    let constantPool: [Constant]
    let thisClass: String
    let superClass: String?
    let fields: [FieldInfo]
    let methods: [MethodInfo]

    enum ParseError: Error {
        case invalidMagic
        case truncated
        case unsupportedConstantTag(UInt8)
    }

    init(data: Data) throws {
        var r = BigEndianReader(data: data)
        guard try r.readU32() == 0xCAFEBABE else { throw ParseError.invalidMagic }
        self.minorVersion = try r.readU16()
        self.majorVersion = try r.readU16()

        let cpCount = Int(try r.readU16())
        var cp: [Constant] = Array(repeating: .empty, count: max(1, cpCount))
        var idx = 1
        while idx < cpCount {
            let tag = try r.readU8()
            switch tag {
            case 1: // Utf8
                let len = Int(try r.readU16())
                let bytes = try r.readBytes(len)
                cp[idx] = .utf8(String(data: bytes, encoding: .utf8) ?? "")
                idx += 1
            case 3: // Integer
                cp[idx] = .int(Int32(bitPattern: try r.readU32()))
                idx += 1
            case 4: // Float
                cp[idx] = .float(Float(bitPattern: try r.readU32()))
                idx += 1
            case 5: // Long (occupies 2 slots)
                cp[idx] = .long(Int64(bitPattern: try r.readU64()))
                idx += 2
            case 6: // Double (occupies 2 slots)
                cp[idx] = .double(Double(bitPattern: try r.readU64()))
                idx += 2
            case 7: // Class
                cp[idx] = .classRef(try r.readU16())
                idx += 1
            case 8: // String
                cp[idx] = .stringRef(try r.readU16())
                idx += 1
            case 9, 10, 11: // Fieldref, Methodref, InterfaceMethodref
                let c = try r.readU16()
                let nt = try r.readU16()
                cp[idx] = .memberRef(tag: tag, classIndex: c, nameAndTypeIndex: nt)
                idx += 1
            case 12: // NameAndType
                let n = try r.readU16()
                let d = try r.readU16()
                cp[idx] = .nameAndType(nameIndex: n, descriptorIndex: d)
                idx += 1
            case 15: // MethodHandle
                let kind = try r.readU8()
                let refIdx = try r.readU16()
                cp[idx] = .methodHandle(kind: kind, index: refIdx)
                idx += 1
            case 16: // MethodType
                cp[idx] = .methodType(try r.readU16())
                idx += 1
            case 17, 18: // Dynamic, InvokeDynamic
                let bs = try r.readU16()
                let nt = try r.readU16()
                cp[idx] = .dynamic(tag: tag, bootstrapIndex: bs, nameAndTypeIndex: nt)
                idx += 1
            case 19, 20: // Module, Package
                cp[idx] = .moduleOrPackage(try r.readU16())
                idx += 1
            default:
                throw ParseError.unsupportedConstantTag(tag)
            }
        }
        self.constantPool = cp

        _ = try r.readU16() // access_flags
        let thisIdx = try r.readU16()
        let superIdx = try r.readU16()
        self.thisClass = Self.resolveClassName(cp, thisIdx) ?? ""
        self.superClass = superIdx == 0 ? nil : Self.resolveClassName(cp, superIdx)

        let ifaceCount = Int(try r.readU16())
        for _ in 0..<ifaceCount { _ = try r.readU16() }

        let fieldsCount = Int(try r.readU16())
        var parsedFields: [FieldInfo] = []
        parsedFields.reserveCapacity(fieldsCount)
        for _ in 0..<fieldsCount {
            let flags = try r.readU16()
            let name = Self.resolveUtf8(cp, try r.readU16()) ?? ""
            let desc = Self.resolveUtf8(cp, try r.readU16()) ?? ""
            let attrCount = Int(try r.readU16())
            var constVal: JvmValue? = nil
            for _ in 0..<attrCount {
                let attrName = Self.resolveUtf8(cp, try r.readU16())
                let attrLen = Int(try r.readU32())
                let attrData = try r.readBytes(attrLen)
                if attrName == "ConstantValue", attrData.count >= 2 {
                    let cIdx = (UInt16(attrData[0]) << 8) | UInt16(attrData[1])
                    constVal = Self.resolveConstantValue(cp, cIdx)
                }
            }
            parsedFields.append(FieldInfo(accessFlags: flags, name: name, descriptor: desc, constantValue: constVal))
        }
        self.fields = parsedFields

        let methodsCount = Int(try r.readU16())
        var parsedMethods: [MethodInfo] = []
        parsedMethods.reserveCapacity(methodsCount)
        for _ in 0..<methodsCount {
            let flags = try r.readU16()
            let name = Self.resolveUtf8(cp, try r.readU16()) ?? ""
            let desc = Self.resolveUtf8(cp, try r.readU16()) ?? ""
            let attrCount = Int(try r.readU16())
            var maxStack: UInt16 = 0
            var maxLocals: UInt16 = 0
            var codeData: Data? = nil
            for _ in 0..<attrCount {
                let attrName = Self.resolveUtf8(cp, try r.readU16())
                let attrLen = Int(try r.readU32())
                let attrData = try r.readBytes(attrLen)
                if attrName == "Code", attrData.count >= 8 {
                    maxStack = (UInt16(attrData[0]) << 8) | UInt16(attrData[1])
                    maxLocals = (UInt16(attrData[2]) << 8) | UInt16(attrData[3])
                    let codeLen = Int(
                        (UInt32(attrData[4]) << 24)
                        | (UInt32(attrData[5]) << 16)
                        | (UInt32(attrData[6]) << 8)
                        | UInt32(attrData[7])
                    )
                    if 8 + codeLen <= attrData.count {
                        codeData = attrData.subdata(in: 8..<(8 + codeLen))
                    }
                }
            }
            parsedMethods.append(MethodInfo(
                accessFlags: flags,
                name: name,
                descriptor: desc,
                maxStack: maxStack,
                maxLocals: maxLocals,
                code: codeData
            ))
        }
        self.methods = parsedMethods
    }

    static func resolveUtf8(_ cp: [Constant], _ idx: UInt16) -> String? {
        let i = Int(idx)
        guard i > 0, i < cp.count else { return nil }
        if case .utf8(let s) = cp[i] { return s }
        return nil
    }

    static func resolveClassName(_ cp: [Constant], _ idx: UInt16) -> String? {
        let i = Int(idx)
        guard i > 0, i < cp.count else { return nil }
        if case .classRef(let nameIdx) = cp[i] {
            return resolveUtf8(cp, nameIdx)
        }
        return nil
    }

    static func resolveConstantValue(_ cp: [Constant], _ idx: UInt16) -> JvmValue? {
        let i = Int(idx)
        guard i > 0, i < cp.count else { return nil }
        switch cp[i] {
        case .int(let v): return .int(v)
        case .float(let v): return .float(v)
        case .long(let v): return .long(v)
        case .double(let v): return .double(v)
        case .stringRef(let sIdx):
            if let s = resolveUtf8(cp, sIdx) { return .string(s) }
            return nil
        default: return nil
        }
    }
}

enum JvmValue: Equatable {
    case null
    case int(Int32)
    case long(Int64)
    case float(Float)
    case double(Double)
    case string(String)
    case object(className: String, id: Int)
}

/// Minimal JIT-free stack bytecode interpreter for static constant / `<clinit>` inspection.
final class QuartzJvmInterpreter {
    private(set) var staticFields: [String: JvmValue] = [:]

    func runStaticInitializer(classFile: QuartzClassFile, maxSteps: Int = 50_000) {
        guard let clinit = classFile.methods.first(where: { $0.name == "<clinit>" }),
              let code = clinit.code else {
            return
        }
        var stack: [JvmValue] = []
        var locals: [JvmValue] = Array(repeating: .null, count: max(16, Int(clinit.maxLocals)))
        var pc = 0
        var steps = 0

        while pc < code.count && steps < maxSteps {
            steps += 1
            let op = code[pc]
            pc += 1
            switch op {
            case 0x00: break // nop
            case 0x01: stack.append(.null) // aconst_null
            case 0x02: stack.append(.int(-1)) // iconst_m1
            case 0x03...0x08: stack.append(.int(Int32(op - 0x03))) // iconst_0..5
            case 0x09, 0x0A: stack.append(.long(Int64(op - 0x09))) // lconst_0..1
            case 0x0B...0x0D: stack.append(.float(Float(op - 0x0B))) // fconst_0..2
            case 0x0E, 0x0F: stack.append(.double(Double(op - 0x0E))) // dconst_0..1
            case 0x10: // bipush
                guard pc < code.count else { return }
                let b = Int8(bitPattern: code[pc])
                pc += 1
                stack.append(.int(Int32(b)))
            case 0x11: // sipush
                guard pc + 1 < code.count else { return }
                let s = Int16(bitPattern: (UInt16(code[pc]) << 8) | UInt16(code[pc + 1]))
                pc += 2
                stack.append(.int(Int32(s)))
            case 0x12: // ldc
                guard pc < code.count else { return }
                let idx = UInt16(code[pc])
                pc += 1
                stack.append(QuartzClassFile.resolveConstantValue(classFile.constantPool, idx) ?? .null)
            case 0x13, 0x14: // ldc_w / ldc2_w
                guard pc + 1 < code.count else { return }
                let idx = (UInt16(code[pc]) << 8) | UInt16(code[pc + 1])
                pc += 2
                stack.append(QuartzClassFile.resolveConstantValue(classFile.constantPool, idx) ?? .null)
            case 0x19, 0x15: // aload / iload
                guard pc < code.count else { return }
                let idx = Int(code[pc])
                pc += 1
                stack.append(idx < locals.count ? locals[idx] : .null)
            case 0x1A...0x1D: // iload_0..3
                let idx = Int(op - 0x1A)
                stack.append(idx < locals.count ? locals[idx] : .null)
            case 0x2A...0x2D: // aload_0..3
                let idx = Int(op - 0x2A)
                stack.append(idx < locals.count ? locals[idx] : .null)
            case 0x36, 0x3A: // istore / astore
                guard pc < code.count else { return }
                let idx = Int(code[pc])
                pc += 1
                let v = stack.popLast() ?? .null
                if idx < locals.count { locals[idx] = v }
            case 0x3B...0x3E: // istore_0..3
                let idx = Int(op - 0x3B)
                let v = stack.popLast() ?? .null
                if idx < locals.count { locals[idx] = v }
            case 0x4B...0x4E: // astore_0..3
                let idx = Int(op - 0x4B)
                let v = stack.popLast() ?? .null
                if idx < locals.count { locals[idx] = v }
            case 0x57: // pop
                _ = stack.popLast()
            case 0x59: // dup
                if let top = stack.last { stack.append(top) }
            case 0xB3: // putstatic
                guard pc + 1 < code.count else { return }
                let idx = Int((UInt16(code[pc]) << 8) | UInt16(code[pc + 1]))
                pc += 2
                let val = stack.popLast() ?? .null
                if idx > 0, idx < classFile.constantPool.count,
                   case .memberRef(_, _, let ntIdx) = classFile.constantPool[idx],
                   Int(ntIdx) < classFile.constantPool.count,
                   case .nameAndType(let nameIdx, _) = classFile.constantPool[Int(ntIdx)],
                   let fname = QuartzClassFile.resolveUtf8(classFile.constantPool, nameIdx) {
                    staticFields["\(classFile.thisClass).\(fname)"] = val
                }
            case 0xB1: // return
                return
            default:
                // Unhandled opcode stops cleanly at the first non-trivial method call
                return
            }
        }
    }
}

private struct BigEndianReader {
    let data: Data
    var offset: Int = 0

    mutating func readU8() throws -> UInt8 {
        guard offset < data.count else { throw QuartzClassFile.ParseError.truncated }
        let v = data[offset]
        offset += 1
        return v
    }

    mutating func readU16() throws -> UInt16 {
        guard offset + 2 <= data.count else { throw QuartzClassFile.ParseError.truncated }
        let v = (UInt16(data[offset]) << 8) | UInt16(data[offset + 1])
        offset += 2
        return v
    }

    mutating func readU32() throws -> UInt32 {
        guard offset + 4 <= data.count else { throw QuartzClassFile.ParseError.truncated }
        let v = (UInt32(data[offset]) << 24)
            | (UInt32(data[offset + 1]) << 16)
            | (UInt32(data[offset + 2]) << 8)
            | UInt32(data[offset + 3])
        offset += 4
        return v
    }

    mutating func readU64() throws -> UInt64 {
        let hi = UInt64(try readU32())
        let lo = UInt64(try readU32())
        return (hi << 32) | lo
    }

    mutating func readBytes(_ count: Int) throws -> Data {
        guard count >= 0, offset + count <= data.count else {
            throw QuartzClassFile.ParseError.truncated
        }
        let sub = data.subdata(in: offset..<(offset + count))
        offset += count
        return sub
    }
}
