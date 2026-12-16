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

/* Returns true if `rel_path` (POSIX forward-slash relative path) is a Mojang
 * copyrighted asset or runtime manifest that must be excluded when packing
 * derived structural tables from a prepared resource directory. */
bool is_excluded_asset_path(const std::string& rel_path);

/* Packs derived structural tables from `src_dir` (e.g. official sunrise-prepare
 * output) into a Quartz native QZT1 bundle at `out_archive_path`, stripping all
 * Mojang copyrighted assets (`assets/`, `data/`, `pack.png`, etc.) and recording
 * SHA-256 digests for every packed table. */
bool pack_tables_dir(
    const std::string& src_dir,
    const std::string& minecraft_version,
    const std::string& out_archive_path,
    size_t& packed_files,
    std::string& err);

/* Unpacks a Quartz QZT1 (or legacy HZR3v1) table bundle into `out_dir`,
 * verifying SHA-256 of every entry. */
bool extract_hzr3(
    const std::string& archive_path,
    const std::string& out_dir,
    size_t& extracted_files,
    std::string& err);

} /* namespace pack */
} /* namespace hzr */
