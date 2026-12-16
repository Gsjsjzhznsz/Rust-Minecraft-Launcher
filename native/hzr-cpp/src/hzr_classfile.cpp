#include "hzr_classfile.hpp"

namespace hzr {
namespace bytecode {

namespace {

class BinReader {
public:
    BinReader(const uint8_t* d, size_t l) : d_(d), l_(l), p_(0) {}

    bool need(size_t n, std::string& err) const {
        if (n > l_ || p_ > l_ - n) {
            err = "classfile truncated at offset " + std::to_string(p_);
            return false;
        }
        return true;
    }

    bool u8(uint8_t& out, std::string& err) {
        if (!need(1, err)) return false;
        out = d_[p_++];
        return true;
    }

    bool u16(uint16_t& out, std::string& err) {
        if (!need(2, err)) return false;
        out = static_cast<uint16_t>((static_cast<uint16_t>(d_[p_]) << 8) | d_[p_ + 1]);
        p_ += 2;
        return true;
    }

    bool u32(uint32_t& out, std::string& err) {
        if (!need(4, err)) return false;
        out = (static_cast<uint32_t>(d_[p_]) << 24) |
              (static_cast<uint32_t>(d_[p_ + 1]) << 16) |
              (static_cast<uint32_t>(d_[p_ + 2]) << 8) |
              static_cast<uint32_t>(d_[p_ + 3]);
        p_ += 4;
        return true;
    }

    bool skip(size_t n, std::string& err) {
        if (!need(n, err)) return false;
        p_ += n;
        return true;
    }

    bool bytes(size_t n, std::string& out, std::string& err) {
        if (!need(n, err)) return false;
        out.assign(reinterpret_cast<const char*>(d_ + p_), n);
        p_ += n;
        return true;
    }

private:
    const uint8_t* d_;
    size_t l_;
    size_t p_;
};

bool skip_attributes(BinReader& r, uint16_t& count_out, std::string& err) {
    uint16_t cnt = 0;
    if (!r.u16(cnt, err)) return false;
    count_out = cnt;
    for (uint16_t i = 0; i < cnt; ++i) {
        uint16_t name_idx = 0;
        uint32_t attr_len = 0;
        if (!r.u16(name_idx, err) || !r.u32(attr_len, err)) return false;
        if (!r.skip(attr_len, err)) return false;
    }
    return true;
}

} /* namespace */

std::string ClassFile::cp_utf8(uint16_t idx) const {
    if (idx < cp.size() && cp[idx].tag == 1) return cp[idx].utf8;
    return {};
}

std::string ClassFile::cp_class_name(uint16_t idx) const {
    if (idx < cp.size() && cp[idx].tag == 7) {
        return cp_utf8(cp[idx].index1);
    }
    return {};
}

bool parse_classfile(const uint8_t* data, size_t len, ClassFile& out, std::string& err) {
    out = ClassFile{};
    BinReader r(data, len);
    uint32_t magic = 0;
    if (!r.u32(magic, err)) return false;
    if (magic != 0xCAFEBABEu) {
        err = "invalid JVM classfile magic (expected 0xCAFEBABE)";
        return false;
    }
    if (!r.u16(out.minor_version, err) || !r.u16(out.major_version, err)) return false;

    uint16_t cp_count = 0;
    if (!r.u16(cp_count, err) || cp_count == 0) {
        err = "invalid constant pool count";
        return false;
    }
    out.cp.resize(cp_count);
    for (uint16_t i = 1; i < cp_count; ++i) {
        uint8_t tag = 0;
        if (!r.u8(tag, err)) return false;
        out.cp[i].tag = tag;
        switch (tag) {
            case 1: { /* Utf8 */
                uint16_t ulen = 0;
                if (!r.u16(ulen, err) || !r.bytes(ulen, out.cp[i].utf8, err)) return false;
                break;
            }
            case 3: /* Integer */
            case 4: /* Float */
                if (!r.u32(out.cp[i].u32, err)) return false;
                break;
            case 5: /* Long */
            case 6: { /* Double */
                uint32_t hi = 0, lo = 0;
                if (!r.u32(hi, err) || !r.u32(lo, err)) return false;
                out.cp[i].u64 = (static_cast<uint64_t>(hi) << 32) | lo;
                ++i; /* 8-byte constants occupy two slots */
                break;
            }
            case 7:  /* Class */
            case 8:  /* String */
            case 16: /* MethodType */
            case 19: /* Module */
            case 20: /* Package */
                if (!r.u16(out.cp[i].index1, err)) return false;
                break;
            case 9:  /* Fieldref */
            case 10: /* Methodref */
            case 11: /* InterfaceMethodref */
            case 12: /* NameAndType */
            case 17: /* Dynamic */
            case 18: /* InvokeDynamic */
                if (!r.u16(out.cp[i].index1, err) || !r.u16(out.cp[i].index2, err)) return false;
                break;
            case 15: { /* MethodHandle */
                uint8_t kind = 0;
                if (!r.u8(kind, err) || !r.u16(out.cp[i].index1, err)) return false;
                out.cp[i].u32 = kind;
                break;
            }
            default:
                err = "unknown constant pool tag " + std::to_string(tag);
                return false;
        }
    }

    uint16_t this_idx = 0, super_idx = 0;
    if (!r.u16(out.access_flags, err) || !r.u16(this_idx, err) || !r.u16(super_idx, err)) {
        return false;
    }
    out.this_class = out.cp_class_name(this_idx);
    out.super_class = out.cp_class_name(super_idx);

    uint16_t iface_count = 0;
    if (!r.u16(iface_count, err)) return false;
    out.interfaces.reserve(iface_count);
    for (uint16_t i = 0; i < iface_count; ++i) {
        uint16_t idx = 0;
        if (!r.u16(idx, err)) return false;
        out.interfaces.push_back(out.cp_class_name(idx));
    }

    auto parse_members = [&](std::vector<MemberInfo>& dst) -> bool {
        uint16_t count = 0;
        if (!r.u16(count, err)) return false;
        dst.reserve(count);
        for (uint16_t i = 0; i < count; ++i) {
            MemberInfo m;
            uint16_t name_idx = 0, desc_idx = 0, attr_cnt = 0;
            if (!r.u16(m.access_flags, err) || !r.u16(name_idx, err) || !r.u16(desc_idx, err)) {
                return false;
            }
            m.name = out.cp_utf8(name_idx);
            m.descriptor = out.cp_utf8(desc_idx);
            if (!skip_attributes(r, attr_cnt, err)) return false;
            dst.push_back(std::move(m));
        }
        return true;
    };

    if (!parse_members(out.fields)) return false;
    if (!parse_members(out.methods)) return false;
    if (!skip_attributes(r, out.attributes_count, err)) return false;
    return true;
}

} /* namespace bytecode */
} /* namespace hzr */
