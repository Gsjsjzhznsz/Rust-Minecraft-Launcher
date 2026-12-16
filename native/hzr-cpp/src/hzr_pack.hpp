#pragma once

#include <cstdint>
#include <string>
#include <vector>

namespace hzr {
namespace pack {

struct PackEntry {
    std::string path;
    std::string bucket;
    bool computable = false;
    uint64_t size = 0;
    std::string sha256;
    uint64_t offset = 0;
    uint64_t stored = 0;
    bool compressed = false;
};

struct PackManifest {
    uint32_t format = 0;
    std::string minecraft;
    uint32_t output_version = 0;
    uint32_t schema = 0;
    uint64_t created_unix = 0;
    uint64_t total_bytes = 0;
    uint64_t blob_bytes = 0;
    std::vector<std::string> omitted;
    std::vector<PackEntry> entries;
};

/* Unpacks an HZR3v1 archive into `out_dir`, verifying SHA-256 of every entry. */
bool extract_hzr3(
    const std::string& archive_path,
    const std::string& out_dir,
    size_t& extracted_files,
    std::string& err);

} /* namespace pack */
} /* namespace hzr */
