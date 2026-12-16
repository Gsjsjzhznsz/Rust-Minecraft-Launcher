#include "hzr_pack.hpp"
#include "hzr_crypto.hpp"
#include "hzr_json.hpp"
#include "hzr_zip.hpp"

#include <cstring>
#include <filesystem>
#include <fstream>

namespace fs = std::filesystem;

namespace hzr {
namespace pack {

namespace {

constexpr char kMagic[8] = {'H', 'Z', 'R', '3', 'v', '1', '\0', '\0'};
constexpr uint64_t kHeaderLen = 16;
constexpr uint64_t kAlign = 64;
constexpr uint32_t kFormat = 1;
constexpr uint64_t kMaxManifest = 64ULL << 20;

uint64_t align_up(uint64_t v, uint64_t align) {
    return (v + align - 1) & ~(align - 1);
}

uint64_t rd64le(const uint8_t* p) {
    uint64_t v = 0;
    for (int i = 7; i >= 0; --i) {
        v = (v << 8) | p[i];
    }
    return v;
}

} /* namespace */

bool extract_hzr3(
    const std::string& archive_path,
    const std::string& out_dir,
    size_t& extracted_files,
    std::string& err)
{
    extracted_files = 0;
    std::ifstream f(archive_path, std::ios::binary);
    if (!f) {
        err = archive_path + ": failed to open HZR3 archive";
        return false;
    }

    uint8_t header[kHeaderLen];
    if (!f.read(reinterpret_cast<char*>(header), kHeaderLen)) {
        err = archive_path + ": truncated HZR3 header";
        return false;
    }
    if (std::memcmp(header, kMagic, 8) != 0) {
        err = archive_path + ": not an HZR3 v1 archive";
        return false;
    }
    uint64_t manifest_len = rd64le(header + 8);
    if (manifest_len == 0 || manifest_len > kMaxManifest) {
        err = archive_path + ": manifest length out of range";
        return false;
    }

    std::vector<uint8_t> manifest_bytes(static_cast<size_t>(manifest_len));
    if (!f.read(reinterpret_cast<char*>(manifest_bytes.data()), static_cast<std::streamsize>(manifest_len))) {
        err = archive_path + ": truncated HZR3 manifest";
        return false;
    }

    JsonValue doc;
    if (!JsonValue::parse(manifest_bytes.data(), manifest_bytes.size(), doc, err)) {
        err = archive_path + ": invalid HZR3 manifest JSON: " + err;
        return false;
    }
    const JsonValue* fmt = doc.get("format");
    if (!fmt || !fmt->is_number() || fmt->as_u64() != kFormat) {
        err = archive_path + ": unsupported HZR3 format version";
        return false;
    }
    const JsonValue* entries_val = doc.get("entries");
    if (!entries_val || !entries_val->is_array()) {
        err = archive_path + ": HZR3 manifest missing entries array";
        return false;
    }

    uint64_t blob_base = align_up(kHeaderLen + manifest_len, kAlign);
    fs::path out_root(out_dir);
    std::error_code ec;

    for (const auto& ev : entries_val->as_array()) {
        if (!ev.is_object()) continue;
        const JsonValue* p_val = ev.get("path");
        const JsonValue* sz_val = ev.get("size");
        const JsonValue* sha_val = ev.get("sha256");
        const JsonValue* off_val = ev.get("offset");
        if (!p_val || !p_val->is_string() || !sz_val || !sha_val || !sha_val->is_string() || !off_val) {
            err = archive_path + ": malformed HZR3 entry";
            return false;
        }
        std::string rel = p_val->as_string();
        if (!safe_relative_path(rel)) {
            err = archive_path + ": unsafe HZR3 entry path: " + rel;
            return false;
        }
        uint64_t size = sz_val->as_u64();
        uint64_t offset = off_val->as_u64();
        const JsonValue* comp_val = ev.get("compressed");
        bool compressed = comp_val && comp_val->is_bool() && comp_val->as_bool();
        const JsonValue* stored_val = ev.get("stored");
        uint64_t stored = (stored_val && stored_val->is_number()) ? stored_val->as_u64() : 0;
        if (stored == 0 && !compressed) stored = size;

        std::vector<uint8_t> raw(static_cast<size_t>(stored));
        f.seekg(static_cast<std::streamoff>(blob_base + offset), std::ios::beg);
        if (stored > 0 && !f.read(reinterpret_cast<char*>(raw.data()), static_cast<std::streamsize>(stored))) {
            err = archive_path + ": truncated blob for " + rel;
            return false;
        }

        std::vector<uint8_t> plain;
        const std::vector<uint8_t>* content = &raw;
        if (compressed) {
            if (!inflate_raw(raw.data(), raw.size(), plain, static_cast<size_t>(size), err)) {
                err = archive_path + ": deflate error in " + rel + ": " + err;
                return false;
            }
            content = &plain;
        }
        if (content->size() != size) {
            err = archive_path + ": size mismatch for " + rel;
            return false;
        }
        if (sha256_hex(*content) != sha_val->as_string()) {
            err = archive_path + ": SHA-256 mismatch for " + rel;
            return false;
        }

        fs::path target = out_root / fs::path(rel);
        if (target.has_parent_path()) {
            fs::create_directories(target.parent_path(), ec);
            if (ec) { err = target.parent_path().string() + ": " + ec.message(); return false; }
        }
        std::ofstream out(target, std::ios::binary | std::ios::trunc);
        if (!out) {
            err = target.string() + ": failed to open for writing";
            return false;
        }
        if (!content->empty()) {
            out.write(reinterpret_cast<const char*>(content->data()), static_cast<std::streamsize>(content->size()));
            if (!out) { err = target.string() + ": write failed"; return false; }
        }
        extracted_files++;
    }
    return true;
}

} /* namespace pack */
} /* namespace hzr */
