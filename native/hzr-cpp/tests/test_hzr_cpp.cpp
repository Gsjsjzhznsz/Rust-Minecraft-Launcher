#include "hzr_cpp.h"
#include "hzr_classfile.hpp"
#include "hzr_crypto.hpp"
#include "hzr_json.hpp"
#include "hzr_nbt.hpp"
#include "hzr_pack.hpp"
#include "hzr_tables.hpp"
#include "hzr_zip.hpp"

#include <cassert>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>

namespace fs = std::filesystem;

static void write_u16le(std::vector<uint8_t>& v, uint16_t x) {
    v.push_back(static_cast<uint8_t>(x & 0xFF));
    v.push_back(static_cast<uint8_t>((x >> 8) & 0xFF));
}

static void write_u32le(std::vector<uint8_t>& v, uint32_t x) {
    v.push_back(static_cast<uint8_t>(x & 0xFF));
    v.push_back(static_cast<uint8_t>((x >> 8) & 0xFF));
    v.push_back(static_cast<uint8_t>((x >> 16) & 0xFF));
    v.push_back(static_cast<uint8_t>((x >> 24) & 0xFF));
}

/* Builds a minimal stored-method ZIP archive in memory and writes it to `path`. */
static void make_stored_zip(const fs::path& path, const std::vector<std::pair<std::string, std::string>>& entries) {
    std::vector<uint8_t> zip;
    std::vector<uint32_t> offsets;
    for (const auto& kv : entries) {
        offsets.push_back(static_cast<uint32_t>(zip.size()));
        write_u32le(zip, 0x04034b50u);
        write_u16le(zip, 20);
        write_u16le(zip, 0);
        write_u16le(zip, 0); /* stored */
        write_u16le(zip, 0);
        write_u16le(zip, 0);
        write_u32le(zip, 0);
        write_u32le(zip, static_cast<uint32_t>(kv.second.size()));
        write_u32le(zip, static_cast<uint32_t>(kv.second.size()));
        write_u16le(zip, static_cast<uint16_t>(kv.first.size()));
        write_u16le(zip, 0);
        zip.insert(zip.end(), kv.first.begin(), kv.first.end());
        zip.insert(zip.end(), kv.second.begin(), kv.second.end());
    }
    uint32_t cd_offset = static_cast<uint32_t>(zip.size());
    for (size_t i = 0; i < entries.size(); ++i) {
        const auto& kv = entries[i];
        write_u32le(zip, 0x02014b50u);
        write_u16le(zip, 20);
        write_u16le(zip, 20);
        write_u16le(zip, 0);
        write_u16le(zip, 0);
        write_u16le(zip, 0);
        write_u16le(zip, 0);
        write_u32le(zip, 0);
        write_u32le(zip, static_cast<uint32_t>(kv.second.size()));
        write_u32le(zip, static_cast<uint32_t>(kv.second.size()));
        write_u16le(zip, static_cast<uint16_t>(kv.first.size()));
        write_u16le(zip, 0);
        write_u16le(zip, 0);
        write_u16le(zip, 0);
        write_u16le(zip, 0);
        write_u32le(zip, 0);
        write_u32le(zip, offsets[i]);
        zip.insert(zip.end(), kv.first.begin(), kv.first.end());
    }
    uint32_t cd_size = static_cast<uint32_t>(zip.size()) - cd_offset;
    write_u32le(zip, 0x06054b50u);
    write_u16le(zip, 0);
    write_u16le(zip, 0);
    write_u16le(zip, static_cast<uint16_t>(entries.size()));
    write_u16le(zip, static_cast<uint16_t>(entries.size()));
    write_u32le(zip, cd_size);
    write_u32le(zip, cd_offset);
    write_u16le(zip, 0);

    std::ofstream f(path, std::ios::binary | std::ios::trunc);
    f.write(reinterpret_cast<const char*>(zip.data()), static_cast<std::streamsize>(zip.size()));
}

static std::vector<uint8_t> make_sample_nbt(bool with_states) {
    std::vector<uint8_t> b = {10, 0, 0}; /* root compound, empty name */
    /* "a": int = 7 */
    b.insert(b.end(), {3, 0, 1, 'a', 0, 0, 0, 7});
    /* "shapes": list of int [9] */
    b.insert(b.end(), {9, 0, 6, 's', 'h', 'a', 'p', 'e', 's', 3, 0, 0, 0, 1, 0, 0, 0, 9});
    if (with_states) {
        b.insert(b.end(), {9, 0, 6, 's', 't', 'a', 't', 'e', 's', 10, 0, 0, 0, 1});
        b.insert(b.end(), {8, 0, 4, 'N', 'a', 'm', 'e', 0, 4, 'm', 'i', 'n', 'e', 0});
    }
    b.push_back(0); /* TAG_End root */
    return b;
}

static void test_crypto_and_inflate() {
    assert(hzr::sha1_hex(nullptr, 0) == "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    const char* abc = "abc";
    assert(hzr::sha1_hex(reinterpret_cast<const uint8_t*>(abc), 3) ==
           "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert(hzr::sha256_hex(reinterpret_cast<const uint8_t*>(abc), 3) ==
           "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");

    /* Raw deflate of "hello world" (fixed Huffman): 0xcb,0x48,0xcd,0xc9,0xc9,0x57,0x28,0xcf,0x2f,0xca,0x49,0x01,0x00 */
    const uint8_t deflated[] = {0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0x28, 0xcf, 0x2f, 0xca, 0x49, 0x01, 0x00};
    std::vector<uint8_t> out;
    std::string err;
    assert(hzr::inflate_raw(deflated, sizeof(deflated), out, 11, err));
    assert(std::string(out.begin(), out.end()) == "hello world");
    std::cout << "[PASS] crypto (SHA-1, SHA-256) & RFC 1951 inflate\n";
}

static void test_nbt_strip_restore_and_occlusion() {
    std::string err;
    auto full = make_sample_nbt(true);
    std::vector<uint8_t> stripped, trailer, restored;
    assert(hzr::nbt::strip(full, stripped, trailer, err));
    assert(hzr::nbt::restore(stripped, trailer, restored, err));
    assert(restored == full);

    std::vector<uint8_t> body, rebuilt;
    hzr::nbt::KeySpan span;
    assert(hzr::nbt::strip_key(full, "shapes", body, span, err));
    assert(span.index == 1);
    auto encoded = hzr::nbt::encode_span(span);
    hzr::nbt::KeySpan decoded;
    assert(hzr::nbt::decode_span(encoded, decoded, err));
    assert(decoded.index == 1 && decoded.bytes == span.bytes);
    assert(hzr::nbt::restore_key(body, decoded, rebuilt, err));
    assert(rebuilt == full);

    std::vector<uint8_t> occ_key;
    assert(hzr::nbt::occlusion_key(full, occ_key, err));
    assert(occ_key[0] == 10 && occ_key[2] == 9); /* "occlusion" */
    std::cout << "[PASS] Binary NBT strip/restore/key/occlusion_key\n";
}

static void test_facts_model_states_gameplay_worldgen() {
    std::string err;
    hzr::facts::Table t;
    t.order = {"minecraft:air", "minecraft:oak_stairs", "minecraft:water"};
    t.states["minecraft:air"] = {{}};
    t.states["minecraft:oak_stairs"] = {
        {{"facing", hzr::JsonValue("north")}, {"waterlogged", hzr::JsonValue("true")}},
        {{"facing", hzr::JsonValue("north")}, {"waterlogged", hzr::JsonValue("false")}}
    };
    t.states["minecraft:water"] = {{{"level", hzr::JsonValue("0")}}};

    hzr::JsonValue facts_doc;
    assert(hzr::facts::build(t, facts_doc, err));
    std::string facts_str = facts_doc.dump(false);
    assert(facts_doc.get("states")->as_array().size() == 4);
    assert(facts_doc.get("states")->as_array()[0].as_array()[1].as_bool() == true);
    assert(facts_doc.get("states")->as_array()[1].as_array()[2].as_bool() == true);
    assert(facts_doc.get("states")->as_array()[2].as_array()[2].as_bool() == false);
    assert(facts_doc.get("states")->as_array()[3].as_array()[2].as_bool() == true);

    hzr::JsonValue ms_doc;
    assert(hzr::model_states::derive(
        reinterpret_cast<const uint8_t*>(facts_str.data()), facts_str.size(), ms_doc, err));
    assert(ms_doc.get("minecraft:oak_stairs")->get("states")->as_array().size() == 2);

    hzr::JsonValue flags;
    assert(hzr::worldgen::block_flags(
        reinterpret_cast<const uint8_t*>(facts_str.data()), facts_str.size(), flags, err));
    assert(flags.as_array().size() == 4);

    /* gameplay expand */
    const std::string compact =
        R"({"fields":["hardness","emission"],"constant_fields":["hardness"],"varying_fields":["emission"],"dictionaries":{"hardness":[0.0,1.5],"emission":[0,15]},"blocks":["minecraft:air","minecraft:torch"],"per_block":{"minecraft:air":[0],"minecraft:torch":[1]},"blocks_per_state":[0,1],"per_state":[[0],[1]]})";
    hzr::JsonValue gp_doc;
    assert(hzr::gameplay::expand(
        reinterpret_cast<const uint8_t*>(compact.data()), compact.size(), gp_doc, err));
    assert(gp_doc.get("states")->as_array().size() == 2);
    assert(gp_doc.get("states")->as_array()[1].get("emission")->as_int() == 15);
    std::cout << "[PASS] facts, model_states, gameplay expand, block_flags\n";
}

static void test_zip_and_sunrise_manifests_and_c_abi() {
    fs::path tmp = fs::temp_directory_path() / "hzr_cpp_unit_test";
    std::error_code ec;
    fs::remove_all(tmp, ec);
    fs::create_directories(tmp, ec);

    fs::path jar_path = tmp / "client.jar";
    make_stored_zip(jar_path, {
        {"META-INF/MANIFEST.MF", "manifest"},
        {"assets/minecraft/pack.mcmeta", R"({"pack":{}})"},
        {"assets/../../evil.txt", "blocked"},
        {"data/minecraft/worldgen/biome/plains.json", R"({"temperature":0.8})"},
        {"pack.png", "PNG"}
    });

    fs::path out_dir = tmp / "out";
    hzr::ExtractReceipt receipt;
    std::string err;
    assert(hzr::extract_jar(jar_path.string(), out_dir.string(), nullptr, nullptr, receipt, err));
    assert(receipt.files == 3);
    assert(receipt.skipped.size() == 1);
    assert(!fs::exists(tmp / "evil.txt"));

    size_t mirrored = 0;
    assert(hzr::mirror_worldgen(out_dir.string(), mirrored, err));
    assert(mirrored == 1);
    assert(fs::is_regular_file(out_dir / "worldgen" / "biome" / "plains.json"));

    /* Test Sunrise manifest + block-behaviours fluid_state_definitions C ABI */
    {
        std::ofstream bb(out_dir / "block-behaviours.json", std::ios::binary | std::ios::trunc);
        bb << R"({"blocks":{}})";
    }
    {
        fs::create_directories(out_dir / "biome-parameters", ec);
        std::ofstream bp(out_dir / "biome-parameters" / "overworld.json", std::ios::binary | std::ios::trunc);
        bp << R"({"biomes":[]})";
    }
    char cerr_buf[512]{};
    assert(hzr_cpp_write_sunrise_manifests_and_compat(out_dir.string().c_str(), "26.3", cerr_buf, sizeof(cerr_buf)) == 0);
    assert(fs::is_regular_file(out_dir / "worldgen" / "biome_parameters" / "overworld.json"));
    {
        std::ifstream bb(out_dir / "block-behaviours.json", std::ios::binary);
        std::string content((std::istreambuf_iterator<char>(bb)), std::istreambuf_iterator<char>());
        assert(content.find("\"fluid_state_definitions\"") != std::string::npos);
        assert(content.find("\"minecraft:flowing_water\"") != std::string::npos);
    }

    /* Test JVM .class parser via C ABI */
    const uint8_t mini_class[] = {
        0xCA, 0xFE, 0xBA, 0xBE, /* magic */
        0x00, 0x00, 0x00, 0x41, /* minor=0, major=65 (Java 21) */
        0x00, 0x05,             /* cp_count = 5 (indices 1..4) */
        0x07, 0x00, 0x02,       /* #1 Class -> #2 */
        0x01, 0x00, 0x04, 'T', 'e', 's', 't', /* #2 Utf8 "Test" */
        0x07, 0x00, 0x04,       /* #3 Class -> #4 */
        0x01, 0x00, 0x10, 'j','a','v','a','/','l','a','n','g','/','O','b','j','e','c','t', /* #4 */
        0x00, 0x21,             /* access_flags */
        0x00, 0x01,             /* this_class = #1 */
        0x00, 0x03,             /* super_class = #3 */
        0x00, 0x00,             /* interfaces_count = 0 */
        0x00, 0x00,             /* fields_count = 0 */
        0x00, 0x00,             /* methods_count = 0 */
        0x00, 0x00              /* attributes_count = 0 */
    };
    hzr_class_summary_t summary{};
    assert(hzr_cpp_parse_classfile(mini_class, sizeof(mini_class), &summary, cerr_buf, sizeof(cerr_buf)) == 0);
    assert(summary.major_version == 65);
    assert(std::string(summary.this_class) == "Test");
    assert(std::string(summary.super_class) == "java/lang/Object");

    /* Test atomic swap_into_place */
    fs::path staging = tmp / ".res.assembling";
    fs::path target = tmp / "res";
    fs::create_directories(staging, ec);
    fs::create_directories(target, ec);
    { std::ofstream f(staging / "new.txt"); f << "new"; }
    { std::ofstream f(target / "old.txt"); f << "old"; }
    assert(hzr_cpp_swap_into_place(staging.string().c_str(), target.string().c_str(), cerr_buf, sizeof(cerr_buf)) == 0);
    assert(fs::is_regular_file(target / "new.txt"));
    assert(!fs::exists(target / "old.txt"));

    fs::remove_all(tmp, ec);
    std::cout << "[PASS] ZIP/JAR extract, zip-slip guard, Sunrise compat, JVM .class parser, atomic swap\n";
}

int main() {
    std::cout << "Running " << hzr_cpp_version() << " unit tests...\n";
    test_crypto_and_inflate();
    test_nbt_strip_restore_and_occlusion();
    test_facts_model_states_gameplay_worldgen();
    test_zip_and_sunrise_manifests_and_c_abi();
    std::cout << "ALL HZR-CPP UNIT TESTS PASSED!\n";
    return 0;
}
