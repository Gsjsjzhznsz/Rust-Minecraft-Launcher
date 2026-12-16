#pragma once

#include <cstdint>
#include <map>
#include <string>
#include <vector>

namespace hzr {

struct AssetObject {
    std::string hash;
    uint64_t size = 0;
};

struct AssetIndex {
    std::map<std::string, AssetObject> objects;

    bool parse(const uint8_t* data, size_t len, std::string& err);
    const AssetObject* find(const std::string& name) const;
};

enum class ImportKind {
    Sounds,
    Fonts,
    Languages,
    Panorama,
    Packs
};

struct ExtractReceipt {
    size_t files = 0;
    uint64_t bytes = 0;
    size_t jar_files = 0;
    size_t store_files = 0;
    std::vector<std::string> fell_back_to_jar;
    std::vector<std::string> skipped;
};

struct ZipEntryMeta {
    std::string name;
    uint16_t compression_method = 0;
    uint32_t compressed_size = 0;
    uint32_t uncompressed_size = 0;
    uint32_t local_header_offset = 0;
};

class ZipArchive {
public:
    bool open(const std::string& path, std::string& err);
    const std::vector<ZipEntryMeta>& entries() const { return entries_; }
    bool read_entry(const ZipEntryMeta& meta, std::vector<uint8_t>& out, std::string& err) const;

private:
    std::vector<uint8_t> raw_;
    std::vector<ZipEntryMeta> entries_;
};

bool wanted_from_jar(const std::string& name);
bool indexed_prefix(const std::string& name);
bool safe_relative_path(const std::string& name);
std::string asset_object_path(const std::string& store_dir, const std::string& hash);

bool extract_jar(
    const std::string& jar_path,
    const std::string& out_dir,
    const AssetIndex* index,
    const std::string* store_dir,
    ExtractReceipt& receipt,
    std::string& err);

bool mirror_worldgen(const std::string& out_dir, size_t& copied_out, std::string& err);

bool import_indexed(
    const std::string& out_dir,
    const AssetIndex& index,
    const std::string& store_dir,
    const std::vector<ImportKind>& imports,
    ExtractReceipt& receipt,
    std::string& err);

} /* namespace hzr */
