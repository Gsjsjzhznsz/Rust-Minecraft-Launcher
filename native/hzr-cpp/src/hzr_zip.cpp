#include "hzr_zip.hpp"
#include "hzr_crypto.hpp"
#include "hzr_json.hpp"

#include <cstring>
#include <filesystem>
#include <fstream>

namespace fs = std::filesystem;

namespace hzr {

namespace {

uint16_t rd16le(const uint8_t* p) {
    return static_cast<uint16_t>(p[0] | (static_cast<uint16_t>(p[1]) << 8));
}

uint32_t rd32le(const uint8_t* p) {
    return static_cast<uint32_t>(p[0]) |
           (static_cast<uint32_t>(p[1]) << 8) |
           (static_cast<uint32_t>(p[2]) << 16) |
           (static_cast<uint32_t>(p[3]) << 24);
}

bool starts_with(const std::string& s, const char* prefix) {
    size_t n = std::strlen(prefix);
    return s.size() >= n && s.compare(0, n, prefix) == 0;
}

bool read_file_bytes(const fs::path& p, std::vector<uint8_t>& out, std::string& err) {
    std::ifstream f(p, std::ios::binary | std::ios::ate);
    if (!f) {
        err = p.string() + ": failed to open for reading";
        return false;
    }
    auto sz = f.tellg();
    if (sz < 0) {
        err = p.string() + ": failed to determine file size";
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

bool write_member_file(const fs::path& out_root, const std::string& rel, const uint8_t* data, size_t len, std::string& err) {
    fs::path target = out_root / fs::path(rel);
    std::error_code ec;
    if (target.has_parent_path()) {
        fs::create_directories(target.parent_path(), ec);
        if (ec) {
            err = target.parent_path().string() + ": " + ec.message();
            return false;
        }
    }
    std::ofstream f(target, std::ios::binary | std::ios::trunc);
    if (!f) {
        err = target.string() + ": failed to open for writing";
        return false;
    }
    if (len > 0) {
        f.write(reinterpret_cast<const char*>(data), static_cast<std::streamsize>(len));
        if (!f) {
            err = target.string() + ": write failed";
            return false;
        }
    }
    return true;
}

bool import_matches(ImportKind kind, const std::string& name) {
    switch (kind) {
        case ImportKind::Sounds: return starts_with(name, "minecraft/sounds/");
        case ImportKind::Fonts: return starts_with(name, "minecraft/font/");
        case ImportKind::Languages: return starts_with(name, "minecraft/lang/") || name == "pack.mcmeta";
        case ImportKind::Panorama: return starts_with(name, "minecraft/textures/gui/title/background/");
        case ImportKind::Packs: return starts_with(name, "minecraft/resourcepacks/");
    }
    return false;
}

} /* namespace */

bool AssetIndex::parse(const uint8_t* data, size_t len, std::string& err) {
    objects.clear();
    JsonValue root;
    if (!JsonValue::parse(data, len, root, err)) {
        err = "asset index JSON parse error: " + err;
        return false;
    }
    const JsonValue* objs = root.get("objects");
    if (!objs || !objs->is_object()) {
        err = "asset index missing 'objects' map";
        return false;
    }
    for (const auto& kv : objs->as_object()) {
        if (!kv.second.is_object()) continue;
        const JsonValue* h = kv.second.get("hash");
        const JsonValue* s = kv.second.get("size");
        if (!h || !h->is_string()) continue;
        AssetObject obj;
        obj.hash = h->as_string();
        obj.size = (s && s->is_number()) ? s->as_u64() : 0;
        objects[kv.first] = std::move(obj);
    }
    return true;
}

const AssetObject* AssetIndex::find(const std::string& name) const {
    auto it = objects.find(name);
    return it == objects.end() ? nullptr : &it->second;
}

bool wanted_from_jar(const std::string& name) {
    if (name.empty() || name.back() == '/') return false;
    return starts_with(name, "assets/") || starts_with(name, "data/") || name == "pack.png";
}

bool indexed_prefix(const std::string& name) {
    return starts_with(name, "minecraft/sounds/") ||
           starts_with(name, "minecraft/font/") ||
           starts_with(name, "minecraft/lang/") ||
           starts_with(name, "minecraft/textures/gui/title/background/");
}

bool safe_relative_path(const std::string& name) {
    if (name.empty() || name[0] == '/' || name[0] == '\\') return false;
    size_t i = 0;
    while (i < name.size()) {
        size_t slash = name.find('/', i);
        size_t end = (slash == std::string::npos) ? name.size() : slash;
        size_t part_len = end - i;
        if (part_len == 0) return false;
        if (part_len == 1 && name[i] == '.') return false;
        if (part_len == 2 && name[i] == '.' && name[i + 1] == '.') return false;
        if (slash == std::string::npos) break;
        i = slash + 1;
    }
    return true;
}

std::string asset_object_path(const std::string& store_dir, const std::string& hash) {
    if (hash.size() < 2) return (fs::path(store_dir) / hash).string();
    return (fs::path(store_dir) / hash.substr(0, 2) / hash).string();
}

bool ZipArchive::open(const std::string& path, std::string& err) {
    entries_.clear();
    if (!read_file_bytes(path, raw_, err)) return false;
    if (raw_.size() < 22) {
        err = path + ": file too small to be a ZIP/JAR archive";
        return false;
    }

    /* Locate End of Central Directory (EOCD) signature 0x06054b50 */
    size_t max_back = std::min<size_t>(raw_.size(), 22 + 65535);
    size_t eocd_pos = std::string::npos;
    for (size_t back = 22; back <= max_back; ++back) {
        size_t pos = raw_.size() - back;
        if (rd32le(raw_.data() + pos) == 0x06054b50u) {
            uint16_t comment_len = rd16le(raw_.data() + pos + 20);
            if (pos + 22 + comment_len == raw_.size()) {
                eocd_pos = pos;
                break;
            }
        }
    }
    if (eocd_pos == std::string::npos) {
        err = path + ": ZIP end-of-central-directory record not found";
        return false;
    }

    uint16_t total_entries = rd16le(raw_.data() + eocd_pos + 10);
    uint32_t cd_size = rd32le(raw_.data() + eocd_pos + 12);
    uint32_t cd_offset = rd32le(raw_.data() + eocd_pos + 16);
    if (static_cast<uint64_t>(cd_offset) + cd_size > raw_.size()) {
        err = path + ": ZIP central directory out of bounds";
        return false;
    }

    entries_.reserve(total_entries);
    size_t p = cd_offset;
    size_t cd_end = static_cast<size_t>(cd_offset) + cd_size;
    while (p + 46 <= cd_end) {
        if (rd32le(raw_.data() + p) != 0x02014b50u) {
            err = path + ": invalid ZIP central directory entry signature";
            return false;
        }
        uint16_t method = rd16le(raw_.data() + p + 10);
        uint32_t comp_size = rd32le(raw_.data() + p + 20);
        uint32_t uncomp_size = rd32le(raw_.data() + p + 24);
        uint16_t name_len = rd16le(raw_.data() + p + 28);
        uint16_t extra_len = rd16le(raw_.data() + p + 30);
        uint16_t comment_len = rd16le(raw_.data() + p + 32);
        uint32_t local_off = rd32le(raw_.data() + p + 42);
        size_t next = p + 46 + name_len + extra_len + comment_len;
        if (next > cd_end) {
            err = path + ": truncated ZIP central directory entry";
            return false;
        }
        ZipEntryMeta meta;
        meta.name.assign(reinterpret_cast<const char*>(raw_.data() + p + 46), name_len);
        meta.compression_method = method;
        meta.compressed_size = comp_size;
        meta.uncompressed_size = uncomp_size;
        meta.local_header_offset = local_off;
        entries_.push_back(std::move(meta));
        p = next;
    }
    return true;
}

bool ZipArchive::read_entry(const ZipEntryMeta& meta, std::vector<uint8_t>& out, std::string& err) const {
    size_t loff = meta.local_header_offset;
    if (loff + 30 > raw_.size() || rd32le(raw_.data() + loff) != 0x04034b50u) {
        err = meta.name + ": invalid ZIP local file header";
        return false;
    }
    uint16_t name_len = rd16le(raw_.data() + loff + 26);
    uint16_t extra_len = rd16le(raw_.data() + loff + 28);
    size_t data_off = loff + 30 + name_len + extra_len;
    if (data_off + meta.compressed_size > raw_.size()) {
        err = meta.name + ": ZIP entry data out of bounds";
        return false;
    }
    const uint8_t* src = raw_.data() + data_off;
    if (meta.compression_method == 0) {
        out.assign(src, src + meta.compressed_size);
        return true;
    }
    if (meta.compression_method == 8) {
        if (!inflate_raw(src, meta.compressed_size, out, meta.uncompressed_size, err)) {
            err = meta.name + ": inflate failed: " + err;
            return false;
        }
        return true;
    }
    err = meta.name + ": unsupported ZIP compression method " + std::to_string(meta.compression_method);
    return false;
}

bool extract_jar(
    const std::string& jar_path,
    const std::string& out_dir,
    const AssetIndex* index,
    const std::string* store_dir,
    ExtractReceipt& receipt,
    std::string& err)
{
    ZipArchive archive;
    if (!archive.open(jar_path, err)) return false;

    fs::path out_root(out_dir);
    std::vector<uint8_t> buf;
    for (const auto& entry : archive.entries()) {
        if (!wanted_from_jar(entry.name)) continue;
        if (!safe_relative_path(entry.name)) {
            receipt.skipped.push_back(entry.name);
            continue;
        }

        if (index && store_dir && starts_with(entry.name, "assets/")) {
            std::string stripped = entry.name.substr(7);
            if (indexed_prefix(stripped)) {
                const AssetObject* obj = index->find(stripped);
                if (obj) {
                    std::string src_path = asset_object_path(*store_dir, obj->hash);
                    std::vector<uint8_t> store_bytes;
                    std::string read_err;
                    if (read_file_bytes(src_path, store_bytes, read_err) &&
                        sha1_hex(store_bytes) == obj->hash)
                    {
                        if (!write_member_file(out_root, entry.name, store_bytes.data(), store_bytes.size(), err)) {
                            return false;
                        }
                        receipt.files++;
                        receipt.store_files++;
                        receipt.bytes += store_bytes.size();
                        continue;
                    } else {
                        receipt.fell_back_to_jar.push_back(entry.name);
                    }
                }
            }
        }

        if (!archive.read_entry(entry, buf, err)) return false;
        if (!write_member_file(out_root, entry.name, buf.data(), buf.size(), err)) return false;
        receipt.files++;
        receipt.jar_files++;
        receipt.bytes += buf.size();
    }
    return true;
}

bool mirror_worldgen(const std::string& out_dir, size_t& copied_out, std::string& err) {
    copied_out = 0;
    fs::path data = fs::path(out_dir) / "data" / "minecraft";
    bool found = false;
    const std::pair<const char*, const char*> pairs[2] = {
        {"worldgen", "worldgen"},
        {"structure", "worldgen/structure/minecraft"}
    };
    std::error_code ec;
    for (const auto& pair : pairs) {
        fs::path from = data / pair.first;
        if (!fs::is_directory(from, ec)) continue;
        found = true;
        fs::path to = fs::path(out_dir) / pair.second;
        fs::create_directories(to, ec);
        if (ec) { err = to.string() + ": " + ec.message(); return false; }

        for (auto it = fs::recursive_directory_iterator(from, ec);
             it != fs::recursive_directory_iterator(); ++it)
        {
            if (ec) { err = from.string() + ": " + ec.message(); return false; }
            fs::path rel = fs::relative(it->path(), from, ec);
            if (ec) { err = it->path().string() + ": " + ec.message(); return false; }
            fs::path target = to / rel;
            if (it->is_directory(ec)) {
                fs::create_directories(target, ec);
                if (ec) { err = target.string() + ": " + ec.message(); return false; }
            } else if (it->is_regular_file(ec)) {
                if (target.has_parent_path()) {
                    fs::create_directories(target.parent_path(), ec);
                    if (ec) { err = target.parent_path().string() + ": " + ec.message(); return false; }
                }
                fs::copy_file(it->path(), target, fs::copy_options::overwrite_existing, ec);
                if (ec) { err = it->path().string() + ": " + ec.message(); return false; }
                copied_out++;
            }
        }
    }
    if (!found) {
        err = data.string() + ": the jar carried neither data/minecraft/worldgen nor .../structure";
        return false;
    }
    return true;
}

bool import_indexed(
    const std::string& out_dir,
    const AssetIndex& index,
    const std::string& store_dir,
    const std::vector<ImportKind>& imports,
    ExtractReceipt& receipt,
    std::string& err)
{
    fs::path out_root(out_dir);
    for (const auto& kv : index.objects) {
        const std::string& name = kv.first;
        const AssetObject& obj = kv.second;
        bool wanted = false;
        for (ImportKind kind : imports) {
            if (import_matches(kind, name)) {
                wanted = true;
                break;
            }
        }
        if (!wanted) continue;
        if (!safe_relative_path(name)) {
            receipt.skipped.push_back(name);
            continue;
        }
        std::string src = asset_object_path(store_dir, obj.hash);
        std::vector<uint8_t> bytes;
        std::string read_err;
        if (!read_file_bytes(src, bytes, read_err)) {
            receipt.skipped.push_back(name);
            continue;
        }
        if (obj.size != 0 && bytes.size() != obj.size) {
            receipt.skipped.push_back(name + ": size mismatch");
            continue;
        }
        if (sha1_hex(bytes) != obj.hash) {
            receipt.skipped.push_back(name + ": sha1 does not match the index");
            continue;
        }
        if (!write_member_file(out_root, "assets/" + name, bytes.data(), bytes.size(), err)) {
            return false;
        }
        receipt.files++;
        receipt.store_files++;
        receipt.bytes += bytes.size();
    }
    return true;
}

} /* namespace hzr */
