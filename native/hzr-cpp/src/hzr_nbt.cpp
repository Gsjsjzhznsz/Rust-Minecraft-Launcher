#include "hzr_nbt.hpp"

#include <cstring>

namespace hzr {
namespace nbt {

namespace {

class NbtReader {
public:
    NbtReader(const uint8_t* bytes, size_t len) : bytes_(bytes), len_(len), at_(0) {}

    size_t pos() const { return at_; }

    bool need(size_t count, std::string& err) const {
        if (count > len_ || at_ > len_ - count) {
            err = "truncated at " + std::to_string(at_) + ": needs " + std::to_string(count) + " bytes";
            return false;
        }
        return true;
    }

    bool u8(uint8_t& out, std::string& err) {
        if (!need(1, err)) return false;
        out = bytes_[at_++];
        return true;
    }

    bool u16(uint16_t& out, std::string& err) {
        if (!need(2, err)) return false;
        out = static_cast<uint16_t>((static_cast<uint16_t>(bytes_[at_]) << 8) | bytes_[at_ + 1]);
        at_ += 2;
        return true;
    }

    bool i32(int32_t& out, std::string& err) {
        if (!need(4, err)) return false;
        uint32_t v = (static_cast<uint32_t>(bytes_[at_]) << 24) |
                     (static_cast<uint32_t>(bytes_[at_ + 1]) << 16) |
                     (static_cast<uint32_t>(bytes_[at_ + 2]) << 8) |
                     static_cast<uint32_t>(bytes_[at_ + 3]);
        at_ += 4;
        out = static_cast<int32_t>(v);
        return true;
    }

    bool skip(size_t count, std::string& err) {
        if (!need(count, err)) return false;
        at_ += count;
        return true;
    }

    bool string(std::string& out, std::string& err) {
        uint16_t slen = 0;
        if (!u16(slen, err)) return false;
        if (!need(slen, err)) return false;
        out.assign(reinterpret_cast<const char*>(bytes_ + at_), slen);
        at_ += slen;
        return true;
    }

    bool payload(uint8_t tag, std::string& err, int depth = 0) {
        if (depth > 512) {
            err = "NBT nesting depth exceeded";
            return false;
        }
        switch (tag) {
            case 1: return skip(1, err);
            case 2: return skip(2, err);
            case 3: return skip(4, err);
            case 4: return skip(8, err);
            case 5: return skip(4, err);
            case 6: return skip(8, err);
            case 7: {
                int32_t length = 0;
                if (!i32(length, err)) return false;
                if (length < 0) {
                    err = "negative byte-array length at " + std::to_string(at_);
                    return false;
                }
                return skip(static_cast<size_t>(length), err);
            }
            case 8: {
                std::string dummy;
                return string(dummy, err);
            }
            case 9: {
                uint8_t elem = 0;
                int32_t length = 0;
                if (!u8(elem, err) || !i32(length, err)) return false;
                if (length < 0) {
                    err = "negative list length at " + std::to_string(at_);
                    return false;
                }
                if (elem == 0 && length > 0) {
                    err = "list of TAG_End at " + std::to_string(at_);
                    return false;
                }
                for (int32_t i = 0; i < length; ++i) {
                    if (!payload(elem, err, depth + 1)) return false;
                }
                return true;
            }
            case 10: {
                while (true) {
                    uint8_t inner = 0;
                    if (!u8(inner, err)) return false;
                    if (inner == 0) return true;
                    std::string dummy;
                    if (!string(dummy, err)) return false;
                    if (!payload(inner, err, depth + 1)) return false;
                }
            }
            case 11: {
                int32_t length = 0;
                if (!i32(length, err)) return false;
                if (length < 0 || static_cast<size_t>(length) > len_ / 4) {
                    err = "bad int-array length at " + std::to_string(at_);
                    return false;
                }
                return skip(static_cast<size_t>(length) * 4, err);
            }
            case 12: {
                int32_t length = 0;
                if (!i32(length, err)) return false;
                if (length < 0 || static_cast<size_t>(length) > len_ / 8) {
                    err = "bad long-array length at " + std::to_string(at_);
                    return false;
                }
                return skip(static_cast<size_t>(length) * 8, err);
            }
            default:
                err = "unknown tag " + std::to_string(tag) + " at " + std::to_string(at_);
                return false;
        }
    }

private:
    const uint8_t* bytes_;
    size_t len_;
    size_t at_;
};

} /* namespace */

bool entries(const uint8_t* bytes, size_t len, std::vector<Entry>& out, std::string& err) {
    out.clear();
    NbtReader reader(bytes, len);
    uint8_t root_tag = 0;
    if (!reader.u8(root_tag, err)) return false;
    if (root_tag != 10) {
        err = "the root is not a compound";
        return false;
    }
    std::string root_name;
    if (!reader.string(root_name, err)) return false;
    while (true) {
        size_t start = reader.pos();
        uint8_t tag = 0;
        if (!reader.u8(tag, err)) return false;
        if (tag == 0) return true;
        std::string name;
        if (!reader.string(name, err)) return false;
        if (!reader.payload(tag, err)) return false;
        out.push_back(Entry{std::move(name), start, reader.pos()});
    }
}

bool strip(
    const std::vector<uint8_t>& bytes,
    std::vector<uint8_t>& stripped,
    std::vector<uint8_t>& blob,
    std::string& err)
{
    std::vector<Entry> list;
    if (!entries(bytes, list, err)) return false;
    if (list.empty()) {
        err = "the root compound is empty";
        return false;
    }
    const Entry& last = list.back();
    if (last.name != "states") {
        err = "the last key is " + last.name + ", not states; this table has no trailer to split";
        return false;
    }
    if (last.end != bytes.size() - 1 || bytes.back() != 0) {
        err = "the states entry does not end at the compound's terminator";
        return false;
    }
    stripped.assign(bytes.begin(), bytes.begin() + static_cast<ptrdiff_t>(last.start));
    stripped.push_back(0);
    blob.assign(
        bytes.begin() + static_cast<ptrdiff_t>(last.start),
        bytes.begin() + static_cast<ptrdiff_t>(last.end));
    return true;
}

bool restore(
    const std::vector<uint8_t>& stripped,
    const std::vector<uint8_t>& blob,
    std::vector<uint8_t>& out,
    std::string& err)
{
    if (stripped.empty() || stripped.back() != 0) {
        err = "the stripped table does not end with a terminator";
        return false;
    }
    out.clear();
    out.reserve(stripped.size() + blob.size());
    out.insert(out.end(), stripped.begin(), stripped.end() - 1);
    out.insert(out.end(), blob.begin(), blob.end());
    out.push_back(0);
    return true;
}

bool strip_key(
    const std::vector<uint8_t>& bytes,
    const std::string& name,
    std::vector<uint8_t>& body,
    KeySpan& span,
    std::string& err)
{
    std::vector<Entry> list;
    if (!entries(bytes, list, err)) return false;
    for (size_t i = 0; i < list.size(); ++i) {
        if (list[i].name == name) {
            const Entry& e = list[i];
            body.clear();
            body.reserve(bytes.size() - (e.end - e.start));
            body.insert(body.end(), bytes.begin(), bytes.begin() + static_cast<ptrdiff_t>(e.start));
            body.insert(body.end(), bytes.begin() + static_cast<ptrdiff_t>(e.end), bytes.end());
            span.index = i;
            span.bytes.assign(
                bytes.begin() + static_cast<ptrdiff_t>(e.start),
                bytes.begin() + static_cast<ptrdiff_t>(e.end));
            return true;
        }
    }
    err = "no top-level key " + name;
    return false;
}

bool restore_key(
    const std::vector<uint8_t>& body,
    const KeySpan& span,
    std::vector<uint8_t>& out,
    std::string& err)
{
    if (body.empty() || body.back() != 0) {
        err = "the compound does not end with a terminator";
        return false;
    }
    std::vector<Entry> list;
    if (!entries(body, list, err)) return false;
    size_t at = (span.index >= list.size()) ? (body.size() - 1) : list[span.index].start;
    out.clear();
    out.reserve(body.size() + span.bytes.size());
    out.insert(out.end(), body.begin(), body.begin() + static_cast<ptrdiff_t>(at));
    out.insert(out.end(), span.bytes.begin(), span.bytes.end());
    out.insert(out.end(), body.begin() + static_cast<ptrdiff_t>(at), body.end());
    return true;
}

std::vector<uint8_t> encode_span(const KeySpan& span) {
    std::vector<uint8_t> out;
    out.reserve(4 + span.bytes.size());
    uint32_t idx = static_cast<uint32_t>(span.index);
    out.push_back(static_cast<uint8_t>(idx & 0xFFu));
    out.push_back(static_cast<uint8_t>((idx >> 8) & 0xFFu));
    out.push_back(static_cast<uint8_t>((idx >> 16) & 0xFFu));
    out.push_back(static_cast<uint8_t>((idx >> 24) & 0xFFu));
    out.insert(out.end(), span.bytes.begin(), span.bytes.end());
    return out;
}

bool decode_span(const std::vector<uint8_t>& bytes, KeySpan& out, std::string& err) {
    if (bytes.size() < 5) {
        err = "a key file needs at least a tag and an index";
        return false;
    }
    uint32_t idx = static_cast<uint32_t>(bytes[0]) |
                   (static_cast<uint32_t>(bytes[1]) << 8) |
                   (static_cast<uint32_t>(bytes[2]) << 16) |
                   (static_cast<uint32_t>(bytes[3]) << 24);
    out.index = static_cast<size_t>(idx);
    out.bytes.assign(bytes.begin() + 4, bytes.end());
    return true;
}

bool occlusion_key(
    const std::vector<uint8_t>& occlusion_file,
    std::vector<uint8_t>& out,
    std::string& err)
{
    if (occlusion_file.size() < 4 || occlusion_file[0] != 10) {
        err = "occlusion.nbt is not a compound";
        return false;
    }
    const size_t klen = std::strlen(kOcclusionKey);
    out.clear();
    out.reserve(3 + klen + occlusion_file.size() - 3);
    out.push_back(10);
    out.push_back(static_cast<uint8_t>((klen >> 8) & 0xFFu));
    out.push_back(static_cast<uint8_t>(klen & 0xFFu));
    out.insert(out.end(), kOcclusionKey, kOcclusionKey + klen);
    out.insert(out.end(), occlusion_file.begin() + 3, occlusion_file.end());
    return true;
}

} /* namespace nbt */
} /* namespace hzr */
