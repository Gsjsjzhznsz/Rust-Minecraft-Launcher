#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
#include <map>
#include <string>
#include <vector>
#endif

#if defined(_WIN32)
#  define HZR_CPP_EXPORT __declspec(dllexport)
#else
#  define HZR_CPP_EXPORT __attribute__((visibility("default")))
#endif

#ifdef __cplusplus
extern "C" {
#endif

/* ============================================================================
 * Quartz / Sunrise Native Resource Assembler — C ABI (iOS / Android / Rust)
 * ============================================================================ */

typedef struct hzr_assembled_stats {
    size_t unpacked;
    size_t restored_tables;
    size_t derived_files;
    size_t imported_files;
    size_t worldgen_bundles;
    uint64_t bytes;
} hzr_assembled_stats_t;

typedef struct hzr_verified_stats {
    size_t blocks;
    size_t states;
    size_t tables;
    size_t assets;
    size_t worldgen;
} hzr_verified_stats_t;

typedef struct hzr_class_summary {
    uint16_t major_version;
    uint16_t minor_version;
    uint16_t access_flags;
    uint16_t constant_pool_count;
    uint16_t interfaces_count;
    uint16_t fields_count;
    uint16_t methods_count;
    uint16_t attributes_count;
    char this_class[256];
    char super_class[256];
} hzr_class_summary_t;

/* Returns library version string (static storage). */
HZR_CPP_EXPORT const char* hzr_cpp_version(void);

/* Restores shared `_shared/states.bin` trailers for the 5 NBT tables,
 * rebuilds `occlusion` inside `worldgen/blocks/block-properties.nbt`,
 * and mirrors `cached-collision.nbt` -> `worldgen/blocks/cached-collision.nbt`.
 * Returns 0 on success, non-zero on error (message written to err_buf). */
HZR_CPP_EXPORT int hzr_cpp_restore_generated_tables(
    const char* out_dir,
    char* err_buf,
    size_t err_buf_len);

/* Runs the full post-table assembly pipeline in native C++17:
 *  - copies cached-collision.nbt duplicate & asset-index.json
 *  - extracts assets/, data/, pack.png from client.jar (with asset store override)
 *  - mirrors data/minecraft/{worldgen,structure} -> worldgen/
 *  - imports SHA-1 verified indexed assets (Fonts, Languages, Panorama, Packs)
 *  - rebuilds facts.json, model-states.json (+ client-only blockstate synth),
 *    gameplay-facts.json (dictionary expansion), 19 worldgen/<name>.json bundles,
 *    worldgen/block_flags.json, horizon-resources.json, horizon-prepare.json. */
HZR_CPP_EXPORT int hzr_cpp_finish_assembly(
    const char* out_dir,
    const char* client_jar,
    const char* asset_index_json,
    const char* objects_dir,
    hzr_assembled_stats_t* stats_out,
    char* err_buf,
    size_t err_buf_len);

/* End-to-end atomic assembly from a pre-packed HZR3 bundle + client.jar + Mojang
 * asset store into `out_dir` (stages into sibling `.name.assembling`, unpacks HZR3
 * with SHA-256 verification, restores NBT tables, runs finish_assembly, cleans
 * `_shared/`, verifies tree, and atomically swaps into `out_dir`). */
HZR_CPP_EXPORT int hzr_cpp_assemble_bundle_clean(
    const char* bundle_hzr3,
    const char* client_jar,
    const char* asset_index_json,
    const char* objects_dir,
    const char* out_dir,
    hzr_assembled_stats_t* stats_out,
    char* err_buf,
    size_t err_buf_len);

/* Verifies an assembled Sunrise resource tree (facts.json, model-states.json,
 * gameplay-facts.json size & bounds, 5 NBT tables with `states`, non-empty
 * `assets/` and `worldgen/`). */
HZR_CPP_EXPORT int hzr_cpp_verify_resource_tree(
    const char* out_dir,
    hzr_verified_stats_t* verified_out,
    char* err_buf,
    size_t err_buf_len);

/* Writes Sunrise 26.3 `sunrise-resources.json` (schema=7, data_version=5023),
 * `sunrise-prepare.json` (output_version=9), and patches `fluid_state_definitions`
 * into `block-behaviours.json` if missing. */
HZR_CPP_EXPORT int hzr_cpp_write_sunrise_manifests_and_compat(
    const char* out_dir,
    const char* minecraft_version,
    char* err_buf,
    size_t err_buf_len);

/* Removes `_shared/` temporary directory if present. */
HZR_CPP_EXPORT int hzr_cpp_forget_shared(
    const char* out_dir,
    char* err_buf,
    size_t err_buf_len);

/* Atomically swaps `staging_dir` into `out_dir` with rollback on rename failure. */
HZR_CPP_EXPORT int hzr_cpp_swap_into_place(
    const char* staging_dir,
    const char* out_dir,
    char* err_buf,
    size_t err_buf_len);

/* Parses a JVM `.class` buffer (0xCAFEBABE) and fills `summary_out`. */
HZR_CPP_EXPORT int hzr_cpp_parse_classfile(
    const uint8_t* data,
    size_t len,
    hzr_class_summary_t* summary_out,
    char* err_buf,
    size_t err_buf_len);

/* Packs derived structural tables from `src_dir` into a Quartz QZT1 bundle at
 * `out_bundle_path`, stripping all Mojang copyrighted assets (`assets/`, `data/`,
 * `pack.png`, etc.) and recording SHA-256 digests for every packed table. */
HZR_CPP_EXPORT int hzr_cpp_pack_tables_dir(
    const char* src_dir,
    const char* minecraft_version,
    const char* out_bundle_path,
    size_t* packed_files_out,
    char* err_buf,
    size_t err_buf_len);

#ifdef __cplusplus
} /* extern "C" */

namespace hzr {

struct Assembled {
    size_t unpacked = 0;
    size_t restored_tables = 0;
    size_t derived_files = 0;
    size_t imported_files = 0;
    size_t worldgen_bundles = 0;
    uint64_t bytes = 0;
};

struct Verified {
    size_t blocks = 0;
    size_t states = 0;
    size_t tables = 0;
    size_t assets = 0;
    size_t worldgen = 0;
};

bool restore_generated_tables(const std::string& out_dir, std::string& err);

bool finish_assembly(
    const std::string& out_dir,
    const std::string& client_jar,
    const std::string& asset_index_json,
    const std::string& objects_dir,
    Assembled& done,
    std::string& err);

bool assemble_bundle_clean(
    const std::string& bundle_hzr3,
    const std::string& client_jar,
    const std::string& asset_index_json,
    const std::string& objects_dir,
    const std::string& out_dir,
    Assembled& done,
    std::string& err);

bool verify_resource_tree(
    const std::string& out_dir,
    Verified& verified,
    std::string& err);

bool write_sunrise_manifests_and_compat(
    const std::string& out_dir,
    const std::string& minecraft_version,
    std::string& err);

bool forget_shared(const std::string& out_dir, std::string& err);

bool swap_into_place(
    const std::string& staging_dir,
    const std::string& out_dir,
    std::string& err);

std::vector<std::string> missing_from(const std::string& out_dir);

bool pack_tables_dir(
    const std::string& src_dir,
    const std::string& minecraft_version,
    const std::string& out_bundle_path,
    size_t& packed_files,
    std::string& err);

} /* namespace hzr */
#endif
