#include "hzr_pack.hpp"
#include "hzr_crypto.hpp"
#include "hzr_json.hpp"
#include "hzr_zip.hpp"

#include <algorithm>
#include <ctime>
#include <cstring>
#include <filesystem>
#include <fstream>

namespace fs = std::filesystem;

namespace hzr {
namespace pack {

namespace {

constexpr char kQuartzMagic[8] = {'Q', 'Z', 'T', '1', '\0', '\0', '\0', '\0'};
constexpr char kLegacyMagic[8] = {'H', 'Z', 'R', '3', 'v', '1', '\0', '\0'};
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

void wr64le(uint8_t* p, uint64_t v) {
    for (int i = 0; i < 8; ++i) {
        p[i] = static_cast<uint8_t>((v >> (i * 8)) & 0xFFu);
    }
}

bool starts_with(const std::string& s, const char* prefix) {
    size_t n = std::strlen(prefix);
    return s.size() >= n && std::memcmp(s.data(), prefix, n) == 0;
}

bool read_file_bytes(const fs::path& p, std::vector<uint8_t>& out, std::string& err) {
    std::ifstream f(p, std::ios::binary | std::ios::ate);
    if (!f) {
        err = p.string() + ": failed to open for reading";
        return false;
    }
    auto sz = f.tellg();
    if (sz < 0) {
        err = p.string() + ": failed to query file size";
        return false;
    }
    out.resize(static_cast<size_t>(sz));
    f.seekg(0, std::ios::beg);
    if (sz > 0 && !f.read(reinterpret_cast<char*>(out.data()), sz)) {
        err = p.string() + ": failed to read bytes";
        return false;
    }
    return true;
}

} /* namespace */

bool is_excluded_asset_path(const std::string& rel_path) {
    if (rel_path.empty() || rel_path[0] == '.') return true;
    /* Exclude all Mojang copyrighted assets & jar-extracted data trees */
    if (starts_with(rel_path, "assets/") ||
        starts_with(rel_path, "data/") ||
        starts_with(rel_path, "sounds/") ||
        starts_with(rel_path, "textures/") ||
        starts_with(rel_path, "lang/") ||
        starts_with(rel_path, "shaders/") ||
        starts_with(rel_path, "models/") ||
        starts_with(rel_path, "blockstates/") ||
        starts_with(rel_path, "font/") ||
        starts_with(rel_path, "texts/"))
    {
        return true;
    }
    /* Exclude worldgen data copied directly from client.jar (rebuilt on-device),
     * while KEEPING worldgen/blocks/ derived binary tables (block-properties.nbt,
     * cached-support.nbt, cached-collision.nbt). */
    if (starts_with(rel_path, "worldgen/") && !starts_with(rel_path, "worldgen/blocks/")) {
        return true;
    }
    /* Exclude runtime manifests & jar metadata (regenerated on-device) */
    if (rel_path == "pack.png" ||
        rel_path == "pack.mcmeta" ||
        rel_path == "asset-index.json" ||
        rel_path == "sunrise-resources.json" ||
        rel_path == "sunrise-prepare.json" ||
        rel_path == "horizon-resources.json" ||
        rel_path == "horizon-prepare.json")
    {
        return true;
    }
    /* Exclude hidden segments */
    if (rel_path.find("/.") != std::string::npos) return true;
    return false;
}

bool pack_tables_dir(
    const std::string& src_dir,
    const std::string& minecraft_version,
    const std::string& out_archive_path,
    size_t& packed_files,
    std::string& err)
{
    packed_files = 0;
    fs::path root(src_dir);
    std::error_code ec;
    if (!fs::is_directory(root, ec)) {
        err = src_dir + ": source directory does not exist";
        return false;
    }

    std::vector<std::string> rel_paths;
    for (auto it = fs::recursive_directory_iterator(root, ec);
         it != fs::recursive_directory_iterator(); ++it)
    {
        if (ec) {
            err = src_dir + ": directory scan error: " + ec.message();
            return false;
        }
        if (!it->is_regular_file(ec)) continue;
        fs::path rel = fs::relative(it->path(), root, ec);
        if (ec) {
            err = it->path().string() + ": relative path error: " + ec.message();
            return false;
        }
        std::string posix = rel.generic_string();
        if (!safe_relative_path(posix)) continue;
        if (is_excluded_asset_path(posix)) continue;
        rel_paths.push_back(std::move(posix));
    }

    if (rel_paths.empty()) {
        err = src_dir + ": no derived table files found to pack";
        return false;
    }
    std::sort(rel_paths.begin(), rel_paths.end());

    std::vector<std::vector<uint8_t>> payloads;
    payloads.reserve(rel_paths.size());
    JsonValue::Array entries_arr;
    entries_arr.reserve(rel_paths.size());

    uint64_t cursor = 0;
    uint64_t total_bytes = 0;
    for (const auto& rel : rel_paths) {
        std::vector<uint8_t> data;
        if (!read_file_bytes(root / fs::path(rel), data, err)) return false;
        std::string digest = sha256_hex(data);

        JsonValue::Object entry;
        entry["path"] = JsonValue(rel);
        entry["size"] = JsonValue(static_cast<uint64_t>(data.size()));
        entry["sha256"] = JsonValue(std::move(digest));
        entry["offset"] = JsonValue(cursor);
        entry["stored"] = JsonValue(static_cast<uint64_t>(data.size()));
        entry["compressed"] = JsonValue(false);
        entries_arr.push_back(JsonValue(std::move(entry)));

        cursor += static_cast<uint64_t>(data.size());
        total_bytes += static_cast<uint64_t>(data.size());
        payloads.push_back(std::move(data));
    }

    JsonValue::Object manifest;
    manifest["format"] = JsonValue(static_cast<uint64_t>(kFormat));
    manifest["generator"] = JsonValue("quartz-cpp");
    manifest["minecraft"] = JsonValue(minecraft_version);
    manifest["created_unix"] = JsonValue(static_cast<uint64_t>(std::time(nullptr)));
    manifest["total_bytes"] = JsonValue(total_bytes);
    manifest["blob_bytes"] = JsonValue(cursor);
    manifest["entries"] = JsonValue(std::move(entries_arr));

    std::string manifest_str = JsonValue(std::move(manifest)).dump(false);
    uint64_t manifest_len = static_cast<uint64_t>(manifest_str.size());
    uint64_t blob_base = align_up(kHeaderLen + manifest_len, kAlign);
    uint64_t pad_len = blob_base - (kHeaderLen + manifest_len);

    fs::path out_p(out_archive_path);
    if (out_p.has_parent_path()) {
        fs::create_directories(out_p.parent_path(), ec);
        if (ec) {
            err = out_p.parent_path().string() + ": " + ec.message();
            return false;
        }
    }
    std::ofstream out(out_p, std::ios::binary | std::ios::trunc);
    if (!out) {
        err = out_archive_path + ": failed to open for writing";
        return false;
    }

    uint8_t header[kHeaderLen];
    std::memcpy(header, kQuartzMagic, 8);
    wr64le(header + 8, manifest_len);
    out.write(reinterpret_cast<const char*>(header), kHeaderLen);
    out.write(manifest_str.data(), static_cast<std::streamsize>(manifest_len));
    if (pad_len > 0) {
        std::vector<char> zeros(static_cast<size_t>(pad_len), 0);
        out.write(zeros.data(), static_cast<std::streamsize>(pad_len));
    }
    for (const auto& payload : payloads) {
        if (!payload.empty()) {
            out.write(reinterpret_cast<const char*>(payload.data()),
                      static_cast<std::streamsize>(payload.size()));
        }
    }
    if (!out) {
        err = out_archive_path + ": write failed";
        return false;
    }
    packed_files = payloads.size();
    return true;
}

bool extract_hzr3(
    const std::string& archive_path,
    const std::string& out_dir,
    size_t& extracted_files,
    std::string& err)
{
    extracted_files = 0;
    std::ifstream f(archive_path, std::ios::binary);
    if (!f) {
        err = archive_path + ": failed to open table bundle";
        return false;
    }

    uint8_t header[kHeaderLen];
    if (!f.read(reinterpret_cast<char*>(header), kHeaderLen)) {
        err = archive_path + ": truncated bundle header";
        return false;
    }
    bool is_qzt1 = (std::memcmp(header, kQuartzMagic, 8) == 0);
    bool is_legacy = (std::memcmp(header, kLegacyMagic, 8) == 0);
    if (!is_qzt1 && !is_legacy) {
        err = archive_path + ": unrecognized table bundle magic (expected QZT1)";
        return false;
    }
    uint64_t manifest_len = rd64le(header + 8);
    if (manifest_len == 0 || manifest_len > kMaxManifest) {
        err = archive_path + ": manifest length out of range";
        return false;
    }

    std::vector<uint8_t> manifest_bytes(static_cast<size_t>(manifest_len));
    if (!f.read(reinterpret_cast<char*>(manifest_bytes.data()), static_cast<std::streamsize>(manifest_len))) {
        err = archive_path + ": truncated bundle manifest";
        return false;
    }

    JsonValue doc;
    if (!JsonValue::parse(manifest_bytes.data(), manifest_bytes.size(), doc, err)) {
        err = archive_path + ": invalid bundle manifest JSON: " + err;
        return false;
    }
    const JsonValue* fmt = doc.get("format");
    if (!fmt || !fmt->is_number() || fmt->as_u64() != kFormat) {
        err = archive_path + ": unsupported bundle format version";
        return false;
    }
    const JsonValue* entries_val = doc.get("entries");
    if (!entries_val || !entries_val->is_array()) {
        err = archive_path + ": bundle manifest missing entries array";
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
            err = archive_path + ": malformed bundle entry";
            return false;
        }
        std::string rel = p_val->as_string();
        if (!safe_relative_path(rel)) {
            err = archive_path + ": unsafe bundle entry path: " + rel;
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
