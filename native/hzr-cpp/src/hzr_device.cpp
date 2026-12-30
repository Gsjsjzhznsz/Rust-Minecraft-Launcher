#include "hzr_cpp.h"

#include "hzr_classfile.hpp"
#include "hzr_json.hpp"
#include "hzr_nbt.hpp"
#include "hzr_pack.hpp"
#include "hzr_tables.hpp"
#include "hzr_zip.hpp"

#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>

namespace fs = std::filesystem;

namespace hzr {

namespace {

constexpr const char* kTrailerTables[4] = {
    "occlusion.nbt",
    "cached-collision.nbt",
    "movement-properties.nbt",
    "worldgen/blocks/cached-support.nbt"
};

constexpr const char* kBlockProperties = "worldgen/blocks/block-properties.nbt";
constexpr const char* kDuplicateCollision = "worldgen/blocks/cached-collision.nbt";

bool read_bytes(const fs::path& p, std::vector<uint8_t>& out, std::string& err) {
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

bool write_bytes(const fs::path& p, const uint8_t* data, size_t len, uint64_t& written_out, std::string& err) {
    std::error_code ec;
    if (p.has_parent_path()) {
        fs::create_directories(p.parent_path(), ec);
        if (ec) { err = p.parent_path().string() + ": " + ec.message(); return false; }
    }
    std::ofstream f(p, std::ios::binary | std::ios::trunc);
    if (!f) {
        err = p.string() + ": failed to open for writing";
        return false;
    }
    if (len > 0) {
        f.write(reinterpret_cast<const char*>(data), static_cast<std::streamsize>(len));
        if (!f) { err = p.string() + ": write failed"; return false; }
    }
    written_out = static_cast<uint64_t>(len);
    return true;
}

bool write_bytes(const fs::path& p, const std::vector<uint8_t>& v, uint64_t& written_out, std::string& err) {
    return write_bytes(p, v.data(), v.size(), written_out, err);
}

bool write_string(const fs::path& p, const std::string& s, uint64_t& written_out, std::string& err) {
    return write_bytes(p, reinterpret_cast<const uint8_t*>(s.data()), s.size(), written_out, err);
}

size_t count_files_recursive(const fs::path& root) {
    std::error_code ec;
    if (!fs::is_directory(root, ec)) return 0;
    size_t total = 0;
    for (auto it = fs::recursive_directory_iterator(root, ec);
         it != fs::recursive_directory_iterator(); ++it)
    {
        if (ec) break;
        if (it->is_regular_file(ec)) total++;
    }
    return total;
}

void write_c_err(const std::string& err, char* buf, size_t buf_len) {
    if (!buf || buf_len == 0) return;
    size_t n = std::min(err.size(), buf_len - 1);
    std::memcpy(buf, err.data(), n);
    buf[n] = '\0';
}

JsonValue vanilla_fluid_state_definitions() {
    auto make_prop = [](std::initializer_list<const char*> vals) {
        JsonValue::Array arr;
        for (const char* v : vals) arr.push_back(JsonValue(v));
        return JsonValue(std::move(arr));
    };

    JsonValue::Object root;
    {
        JsonValue::Object empty;
        empty["properties"] = JsonValue::make_object();
        JsonValue::Object def;
        def["id"] = JsonValue("minecraft:empty");
        empty["default"] = JsonValue(std::move(def));
        root["minecraft:empty"] = JsonValue(std::move(empty));
    }
    {
        JsonValue::Object fw;
        JsonValue::Object props;
        props["falling"] = make_prop({"true", "false"});
        props["level"] = make_prop({"1", "2", "3", "4", "5", "6", "7", "8"});
        fw["properties"] = JsonValue(std::move(props));
        JsonValue::Object def;
        def["id"] = JsonValue("minecraft:flowing_water");
        JsonValue::Object dprops;
        dprops["falling"] = JsonValue("false");
        dprops["level"] = JsonValue("1");
        def["properties"] = JsonValue(std::move(dprops));
        fw["default"] = JsonValue(std::move(def));
        root["minecraft:flowing_water"] = JsonValue(std::move(fw));
    }
    {
        JsonValue::Object w;
        JsonValue::Object props;
        props["falling"] = make_prop({"true", "false"});
        w["properties"] = JsonValue(std::move(props));
        JsonValue::Object def;
        def["id"] = JsonValue("minecraft:water");
        JsonValue::Object dprops;
        dprops["falling"] = JsonValue("false");
        def["properties"] = JsonValue(std::move(dprops));
        w["default"] = JsonValue(std::move(def));
        root["minecraft:water"] = JsonValue(std::move(w));
    }
    {
        JsonValue::Object fl;
        JsonValue::Object props;
        props["falling"] = make_prop({"true", "false"});
        props["level"] = make_prop({"1", "2", "3", "4", "5", "6", "7", "8"});
        fl["properties"] = JsonValue(std::move(props));
        JsonValue::Object def;
        def["id"] = JsonValue("minecraft:flowing_lava");
        JsonValue::Object dprops;
        dprops["falling"] = JsonValue("false");
        dprops["level"] = JsonValue("1");
        def["properties"] = JsonValue(std::move(dprops));
        fl["default"] = JsonValue(std::move(def));
        root["minecraft:flowing_lava"] = JsonValue(std::move(fl));
    }
    {
        JsonValue::Object l;
        JsonValue::Object props;
        props["falling"] = make_prop({"true", "false"});
        l["properties"] = JsonValue(std::move(props));
        JsonValue::Object def;
        def["id"] = JsonValue("minecraft:lava");
        JsonValue::Object dprops;
        dprops["falling"] = JsonValue("false");
        def["properties"] = JsonValue(std::move(dprops));
        l["default"] = JsonValue(std::move(def));
        root["minecraft:lava"] = JsonValue(std::move(l));
    }
    return JsonValue(std::move(root));
}

} /* namespace */

bool restore_generated_tables(const std::string& out_dir, std::string& err) {
    fs::path out(out_dir);
    fs::path shared = out / "_shared";
    std::error_code ec;

    if (!fs::is_regular_file(shared / "states.bin", ec)) {
        /* Tables were packed directly from official sunrise-prepare (already complete). */
        if (fs::is_regular_file(out / "cached-collision.nbt", ec) &&
            !fs::is_regular_file(out / kDuplicateCollision, ec))
        {
            std::vector<uint8_t> collision;
            uint64_t written = 0;
            if (!read_bytes(out / "cached-collision.nbt", collision, err)) return false;
            if (!write_bytes(out / kDuplicateCollision, collision, written, err)) return false;
        }
        return true;
    }

    std::vector<uint8_t> states;
    if (!read_bytes(shared / "states.bin", states, err)) return false;

    uint64_t written = 0;
    for (const char* table : kTrailerTables) {
        fs::path p = out / table;
        std::vector<uint8_t> body, whole;
        if (!read_bytes(p, body, err)) return false;
        if (!nbt::restore(body, states, whole, err)) return false;
        if (!write_bytes(p, whole, written, err)) return false;
    }

    fs::path bp = out / kBlockProperties;
    std::vector<uint8_t> bp_raw, with_states;
    if (!read_bytes(bp, bp_raw, err)) return false;
    if (!nbt::restore(bp_raw, states, with_states, err)) return false;

    std::vector<uint8_t> idx_bytes;
    if (!read_bytes(shared / "occlusion.index", idx_bytes, err)) return false;
    if (idx_bytes.size() < 4) {
        err = "occlusion.index is too short";
        return false;
    }
    uint32_t key_index = static_cast<uint32_t>(idx_bytes[0]) |
                         (static_cast<uint32_t>(idx_bytes[1]) << 8) |
                         (static_cast<uint32_t>(idx_bytes[2]) << 16) |
                         (static_cast<uint32_t>(idx_bytes[3]) << 24);

    std::vector<uint8_t> occlusion_bytes, occ_key_bytes, rebuilt;
    if (!read_bytes(out / "occlusion.nbt", occlusion_bytes, err)) return false;
    if (!nbt::occlusion_key(occlusion_bytes, occ_key_bytes, err)) return false;

    nbt::KeySpan span;
    span.index = static_cast<size_t>(key_index);
    span.bytes = std::move(occ_key_bytes);
    if (!nbt::restore_key(with_states, span, rebuilt, err)) return false;
    if (!write_bytes(bp, rebuilt, written, err)) return false;

    std::vector<uint8_t> collision;
    if (!read_bytes(out / "cached-collision.nbt", collision, err)) return false;
    if (!write_bytes(out / kDuplicateCollision, collision, written, err)) return false;
    return true;
}

/* Mirror <out>/biome-parameters/<name>.json -> <out>/worldgen/biome_parameters/<name>.json.
 * Official sunrise-prepare (worldgen_tables) copies the data-generator multi-noise
 * reports into worldgen/biome_parameters/ so GeneratorData::load populates
 * multi-noise biome presets (e.g. minecraft:overworld). Without this directory
 * worldgen data loads with empty presets and world creation fails/crashes. */
static bool sync_worldgen_biome_parameters(
    const fs::path& out,
    uint64_t& bytes_copied,
    std::string& err)
{
    bytes_copied = 0;
    std::error_code ec;
    fs::path src_dir = out / "biome-parameters";
    if (!fs::is_directory(src_dir, ec)) {
        return true;
    }
    fs::path dst_dir = out / "worldgen" / "biome_parameters";
    fs::create_directories(dst_dir, ec);
    if (ec) {
        err = dst_dir.string() + ": " + ec.message();
        return false;
    }
    for (const auto& entry : fs::directory_iterator(src_dir, ec)) {
        if (ec) {
            err = src_dir.string() + ": " + ec.message();
            return false;
        }
        if (!entry.is_regular_file(ec) || entry.path().extension() != ".json") {
            continue;
        }
        fs::path dst = dst_dir / entry.path().filename();
        fs::copy_file(entry.path(), dst, fs::copy_options::overwrite_existing, ec);
        if (ec) {
            err = dst.string() + ": " + ec.message();
            return false;
        }
        auto sz = fs::file_size(dst, ec);
        if (!ec) bytes_copied += sz;
    }
    return true;
}

bool finish_assembly(
    const std::string& out_dir,
    const std::string& client_jar,
    const std::string& asset_index_json,
    const std::string& objects_dir,
    Assembled& done,
    std::string& err)
{
    fs::path out(out_dir);
    fs::path shared = out / "_shared";
    uint64_t written = 0;

    /* 1) Duplicate collision table + copy asset-index.json */
    std::vector<uint8_t> collision;
    if (!read_bytes(out / "cached-collision.nbt", collision, err)) return false;
    if (!write_bytes(out / kDuplicateCollision, collision, written, err)) return false;
    done.bytes += written;

    std::vector<uint8_t> index_bytes;
    if (!read_bytes(asset_index_json, index_bytes, err)) return false;
    if (!write_bytes(out / "asset-index.json", index_bytes, written, err)) return false;
    done.bytes += written;

    /* 2) Extract client.jar assets/data/pack.png, mirror worldgen, import indexed store assets */
    AssetIndex assets;
    if (!assets.parse(index_bytes.data(), index_bytes.size(), err)) return false;

    ExtractReceipt extracted;
    if (!extract_jar(client_jar, out_dir, &assets, &objects_dir, extracted, err)) return false;

    size_t mirrored = 0;
    if (!mirror_worldgen(out_dir, mirrored, err)) return false;
    done.derived_files = extracted.files + mirrored;

    ExtractReceipt imported;
    if (!import_indexed(
            out_dir,
            assets,
            objects_dir,
            {ImportKind::Fonts, ImportKind::Languages, ImportKind::Panorama, ImportKind::Packs},
            imported,
            err))
    {
        return false;
    }
    done.imported_files = imported.files;

    /* 3) Rebuild or retain facts.json */
    std::error_code ec;
    std::string facts_str;
    if (fs::is_regular_file(shared / "block-order.json", ec) &&
        fs::is_regular_file(shared / "model-states.json", ec))
    {
        std::vector<uint8_t> order_bytes, state_table_bytes;
        if (!read_bytes(shared / "block-order.json", order_bytes, err)) return false;
        if (!read_bytes(shared / "model-states.json", state_table_bytes, err)) return false;

        JsonValue order_doc;
        if (!JsonValue::parse(order_bytes.data(), order_bytes.size(), order_doc, err)) {
            err = "block-order.json: " + err;
            return false;
        }
        const JsonValue* blocks_arr = order_doc.get("blocks");
        if (!blocks_arr || !blocks_arr->is_array()) {
            err = "block order has no blocks array";
            return false;
        }
        facts::Table tbl;
        tbl.order.reserve(blocks_arr->as_array().size());
        for (const auto& bv : blocks_arr->as_array()) {
            if (!bv.is_string()) { err = "a block name is not a string"; return false; }
            tbl.order.push_back(bv.as_string());
        }
        const JsonValue* defs_v = order_doc.get("defaults");
        if (defs_v && defs_v->is_object()) {
            tbl.has_defaults = true;
            for (const auto& kv : defs_v->as_object()) {
                if (kv.second.is_number()) tbl.defaults[kv.first] = kv.second.as_u64();
            }
        }
        if (!facts::from_model_states(state_table_bytes.data(), state_table_bytes.size(), tbl.states, err)) {
            return false;
        }
        JsonValue built_facts;
        if (!facts::build(tbl, built_facts, err)) return false;
        facts_str = built_facts.dump(false);
        if (!write_string(out / "facts.json", facts_str, written, err)) return false;
        done.bytes += written;
    } else {
        std::vector<uint8_t> existing_facts;
        if (!read_bytes(out / "facts.json", existing_facts, err)) return false;
        facts_str.assign(reinterpret_cast<const char*>(existing_facts.data()), existing_facts.size());
    }

    /* 4) Derive or retain model-states.json */
    if (!fs::is_regular_file(out / "model-states.json", ec)) {
        JsonValue derived_ms;
        if (!model_states::derive(
                reinterpret_cast<const uint8_t*>(facts_str.data()),
                facts_str.size(),
                derived_ms,
                err))
        {
            return false;
        }
        if (!derived_ms.is_object()) {
            err = "model-states derivation did not produce an object";
            return false;
        }
        JsonValue::Object client_only;
        std::vector<std::string> unsupported;
        if (!model_states::synthesize_from_blockstates(
                (out / "assets" / "minecraft" / "blockstates").string(),
                derived_ms.as_object(),
                client_only,
                unsupported,
                err))
        {
            return false;
        }
        for (auto& kv : client_only) {
            derived_ms.as_object()[kv.first] = std::move(kv.second);
        }
        if (!unsupported.empty()) {
            err = std::to_string(unsupported.size()) +
                  " client-only blocks could not be rebuilt from their blockstate files";
            return false;
        }
        std::string ms_str = derived_ms.dump(false);
        if (!write_string(out / "model-states.json", ms_str, written, err)) return false;
        done.bytes += written;
    }

    /* 5) Expand or retain gameplay-facts.json */
    if (fs::is_regular_file(shared / "gameplay.compact.json", ec)) {
        std::vector<uint8_t> compact_bytes;
        if (!read_bytes(shared / "gameplay.compact.json", compact_bytes, err)) return false;
        JsonValue expanded_gp;
        if (!gameplay::expand(compact_bytes.data(), compact_bytes.size(), expanded_gp, err)) return false;
        std::string gp_str = expanded_gp.dump(false);
        if (!write_string(out / "gameplay-facts.json", gp_str, written, err)) return false;
        done.bytes += written;
    } else if (!fs::is_regular_file(out / "gameplay-facts.json", ec)) {
        err = (out / "gameplay-facts.json").string() + ": missing gameplay-facts.json";
        return false;
    }

    /* 6) Write 19 worldgen bundles + block_flags.json */
    size_t wg_count = 0;
    uint64_t wg_bytes = 0;
    if (!worldgen::write_all(out_dir, out_dir, wg_count, wg_bytes, err)) return false;
    done.worldgen_bundles = wg_count;
    done.bytes += wg_bytes;

    JsonValue flags;
    if (!worldgen::block_flags(
            reinterpret_cast<const uint8_t*>(facts_str.data()),
            facts_str.size(),
            flags,
            err))
    {
        return false;
    }
    if (!write_string(out / "worldgen" / "block_flags.json", flags.dump(false), written, err)) return false;
    done.bytes += written;

    uint64_t bp_bytes = 0;
    if (!sync_worldgen_biome_parameters(out, bp_bytes, err)) return false;
    done.bytes += bp_bytes;

    /* 7) Write horizon-resources.json & horizon-prepare.json */
    JsonValue::Object hres;
    hres["schema"] = JsonValue(7);
    hres["minecraft"] = JsonValue("26.3");
    hres["data_version"] = JsonValue(5023);
    if (!write_string(out / "horizon-resources.json", JsonValue(std::move(hres)).dump(false), written, err)) {
        return false;
    }
    done.bytes += written;

    JsonValue::Object hprep;
    hprep["output_version"] = JsonValue(4);
    if (!write_string(out / "horizon-prepare.json", JsonValue(std::move(hprep)).dump(false), written, err)) {
        return false;
    }
    done.bytes += written;

    return true;
}

bool pack_tables_dir(
    const std::string& src_dir,
    const std::string& minecraft_version,
    const std::string& out_bundle_path,
    size_t& packed_files,
    std::string& err)
{
    return pack::pack_tables_dir(src_dir, minecraft_version, out_bundle_path, packed_files, err);
}

bool forget_shared(const std::string& out_dir, std::string& err) {
    fs::path shared = fs::path(out_dir) / "_shared";
    std::error_code ec;
    if (fs::is_directory(shared, ec)) {
        fs::remove_all(shared, ec);
        if (ec) { err = shared.string() + ": " + ec.message(); return false; }
    }
    return true;
}

bool swap_into_place(const std::string& staging_dir, const std::string& out_dir, std::string& err) {
    fs::path staging(staging_dir);
    fs::path out(out_dir);
    fs::path parent = out.parent_path();
    std::string name = out.filename().string();
    if (parent.empty() || name.empty()) {
        err = out_dir + ": invalid output folder path";
        return false;
    }
    fs::path backup = parent / ("." + name + ".previous");
    std::error_code ec;
    if (fs::exists(backup, ec)) {
        fs::remove_all(backup, ec);
        if (ec) { err = backup.string() + ": " + ec.message(); return false; }
    }
    if (fs::exists(out, ec)) {
        fs::rename(out, backup, ec);
        if (ec) { err = out.string() + ": " + ec.message(); return false; }
    }
    fs::rename(staging, out, ec);
    if (ec) {
        std::string rename_err = ec.message();
        if (fs::exists(backup, ec)) {
            fs::rename(backup, out, ec);
        }
        err = out.string() + ": " + rename_err;
        return false;
    }
    if (fs::exists(backup, ec)) {
        fs::remove_all(backup, ec);
        if (ec) { err = backup.string() + ": " + ec.message(); return false; }
    }
    return true;
}

bool verify_resource_tree(const std::string& out_dir, Verified& verified, std::string& err) {
    verified = Verified{};
    fs::path out(out_dir);

    /* 1) facts.json */
    std::vector<uint8_t> facts_bytes;
    if (!read_bytes(out / "facts.json", facts_bytes, err)) return false;
    std::vector<std::string> blocks;
    if (!facts::block_order(facts_bytes.data(), facts_bytes.size(), blocks, err)) return false;
    if (blocks.empty()) {
        err = "facts.json lists no blocks";
        return false;
    }
    verified.blocks = blocks.size();

    /* 2) model-states.json */
    std::vector<uint8_t> ms_bytes;
    if (!read_bytes(out / "model-states.json", ms_bytes, err)) return false;
    JsonValue ms_doc;
    if (!JsonValue::parse(ms_bytes.data(), ms_bytes.size(), ms_doc, err)) {
        err = "model-states.json: " + err;
        return false;
    }
    if (!ms_doc.is_object() || ms_doc.as_object().empty()) {
        err = "model-states.json lists no blocks";
        return false;
    }
    size_t states_total = 0;
    for (const auto& kv : ms_doc.as_object()) {
        const JsonValue* st = kv.second.get("states");
        if (!st || !st->is_array() || st->as_array().empty()) {
            err = "model-states.json: " + kv.first + " lists no states";
            return false;
        }
        states_total += st->as_array().size();
    }
    verified.states = states_total;

    /* 3) gameplay-facts.json size + envelope check */
    fs::path gp = out / "gameplay-facts.json";
    std::error_code ec;
    uint64_t gp_size = fs::file_size(gp, ec);
    if (ec) { err = gp.string() + ": " + ec.message(); return false; }
    if (gp_size < 12ULL) {
        err = gp.string() + ": " + std::to_string(gp_size) + " bytes, too small to be valid";
        return false;
    }
    {
        std::ifstream f(gp, std::ios::binary);
        if (!f) { err = gp.string() + ": failed to open"; return false; }
        char head[2]{};
        f.read(head, 1);
        if (head[0] != '{') {
            err = gp.string() + ": does not open with JSON object";
            return false;
        }
        f.seekg(-1, std::ios::end);
        char last = 0;
        f.read(&last, 1);
        if (last != '}') {
            err = gp.string() + ": does not end like an object";
            return false;
        }
    }

    /* 4) 5 NBT tables must carry `states` */
    const char* nbt_tables[5] = {
        "occlusion.nbt",
        "cached-collision.nbt",
        "movement-properties.nbt",
        "worldgen/blocks/cached-support.nbt",
        kBlockProperties
    };
    for (const char* t : nbt_tables) {
        std::vector<uint8_t> bytes;
        if (!read_bytes(out / t, bytes, err)) return false;
        std::vector<nbt::Entry> list;
        if (!nbt::entries(bytes, list, err)) return false;
        bool has_states = false;
        for (const auto& e : list) {
            if (e.name == "states") { has_states = true; break; }
        }
        if (!has_states) {
            err = std::string(t) + ": no states list";
            return false;
        }
        verified.tables++;
    }

    /* 5) Non-empty assets/ and worldgen/ */
    verified.assets = count_files_recursive(out / "assets");
    if (verified.assets == 0) {
        err = "assets/ is empty";
        return false;
    }
    verified.worldgen = count_files_recursive(out / "worldgen");
    if (verified.worldgen == 0) {
        err = "worldgen/ is empty";
        return false;
    }
    return true;
}

bool assemble_bundle_clean(
    const std::string& bundle_hzr3,
    const std::string& client_jar,
    const std::string& asset_index_json,
    const std::string& objects_dir,
    const std::string& out_dir,
    Assembled& done,
    std::string& err)
{
    done = Assembled{};
    fs::path out(out_dir);
    fs::path parent = out.parent_path();
    std::string name = out.filename().string();
    if (parent.empty() || name.empty()) {
        err = out_dir + ": invalid output path";
        return false;
    }
    std::error_code ec;
    fs::create_directories(parent, ec);
    if (ec) { err = parent.string() + ": " + ec.message(); return false; }

    fs::path staging = parent / ("." + name + ".assembling");
    fs::path prev = parent / ("." + name + ".previous");
    for (const fs::path& p : {staging, prev}) {
        if (fs::exists(p, ec)) {
            fs::remove_all(p, ec);
            if (ec) { err = p.string() + ": " + ec.message(); return false; }
        }
    }
    fs::create_directories(staging, ec);
    if (ec) { err = staging.string() + ": " + ec.message(); return false; }

    if (!pack::extract_hzr3(bundle_hzr3, staging.string(), done.unpacked, err)) return false;
    if (!restore_generated_tables(staging.string(), err)) return false;
    done.restored_tables = 5;
    if (!finish_assembly(staging.string(), client_jar, asset_index_json, objects_dir, done, err)) {
        return false;
    }
    if (!forget_shared(staging.string(), err)) return false;

    Verified v;
    if (!verify_resource_tree(staging.string(), v, err)) return false;
    return swap_into_place(staging.string(), out_dir, err);
}

bool write_sunrise_manifests_and_compat(
    const std::string& out_dir,
    const std::string& minecraft_version,
    std::string& err)
{
    fs::path out(out_dir);
    uint64_t written = 0;

    JsonValue::Object manifest;
    manifest["profile"] = JsonValue("full");
    manifest["schema"] = JsonValue(7);
    manifest["minecraft"] = JsonValue(minecraft_version.empty() ? "26.3" : minecraft_version);
    manifest["data_version"] = JsonValue(5023);
    manifest["device_no_jit"] = JsonValue(true);
    manifest["parser_backend"] = JsonValue("hzr-cpp");
    const std::string manifest_json = JsonValue(std::move(manifest)).dump(true);
    if (!write_string(out / "sunrise-resources.json", manifest_json, written, err)) {
        return false;
    }
    if (!write_string(out / "horizon-resources.json", manifest_json, written, err)) {
        return false;
    }

    JsonValue::Object stamp;
    stamp["output_version"] = JsonValue(9);
    if (!write_string(out / "sunrise-prepare.json", JsonValue(std::move(stamp)).dump(true), written, err)) {
        return false;
    }
    JsonValue::Object horizon_stamp;
    horizon_stamp["output_version"] = JsonValue(5);
    if (!write_string(out / "horizon-prepare.json", JsonValue(std::move(horizon_stamp)).dump(true), written, err)) {
        return false;
    }

    /* Patch fluid_state_definitions into block-behaviours.json if missing */
    fs::path bb = out / "block-behaviours.json";
    std::error_code ec;
    if (fs::is_regular_file(bb, ec)) {
        std::vector<uint8_t> raw_bytes;
        if (!read_bytes(bb, raw_bytes, err)) return false;
        std::string raw(reinterpret_cast<const char*>(raw_bytes.data()), raw_bytes.size());
        if (raw.find("\"fluid_state_definitions\"") == std::string::npos) {
            JsonValue doc;
            if (!JsonValue::parse(raw, doc, err)) {
                err = "block-behaviours.json parse failed: " + err;
                return false;
            }
            if (doc.is_object() && doc.get("fluid_state_definitions") == nullptr) {
                doc.as_object()["fluid_state_definitions"] = vanilla_fluid_state_definitions();
                fs::path tmp = out / "block-behaviours.json.tmp";
                if (!write_string(tmp, doc.dump(false), written, err)) return false;
                fs::rename(tmp, bb, ec);
                if (ec) { err = bb.string() + ": " + ec.message(); return false; }
            }
        }
    }
    uint64_t bp_bytes = 0;
    if (!sync_worldgen_biome_parameters(out, bp_bytes, err)) return false;

    return true;
}

std::vector<std::string> missing_from(const std::string& out_dir) {
    fs::path out(out_dir);
    std::error_code ec;
    std::vector<std::string> missing;
    for (const char* name : {"facts.json", "model-states.json", "gameplay-facts.json", "horizon-resources.json"}) {
        if (!fs::is_regular_file(out / name, ec)) missing.emplace_back(name);
    }
    if (!fs::is_directory(out / "assets", ec)) missing.emplace_back("assets");
    return missing;
}

} /* namespace hzr */

/* ============================================================================
 * C ABI Exports
 * ============================================================================ */
extern "C" {

const char* hzr_cpp_version(void) {
    return "hzr-cpp/1.0.0";
}

int hzr_cpp_restore_generated_tables(const char* out_dir, char* err_buf, size_t err_buf_len) {
    if (!out_dir) {
        hzr::write_c_err("out_dir is null", err_buf, err_buf_len);
        return -1;
    }
    std::string err;
    if (!hzr::restore_generated_tables(out_dir, err)) {
        hzr::write_c_err(err, err_buf, err_buf_len);
        return 1;
    }
    return 0;
}

int hzr_cpp_finish_assembly(
    const char* out_dir,
    const char* client_jar,
    const char* asset_index_json,
    const char* objects_dir,
    hzr_assembled_stats_t* stats_out,
    char* err_buf,
    size_t err_buf_len)
{
    if (!out_dir || !client_jar || !asset_index_json || !objects_dir) {
        hzr::write_c_err("null path argument", err_buf, err_buf_len);
        return -1;
    }
    hzr::Assembled done;
    std::string err;
    if (!hzr::finish_assembly(out_dir, client_jar, asset_index_json, objects_dir, done, err)) {
        hzr::write_c_err(err, err_buf, err_buf_len);
        return 1;
    }
    if (stats_out) {
        stats_out->unpacked = done.unpacked;
        stats_out->restored_tables = done.restored_tables;
        stats_out->derived_files = done.derived_files;
        stats_out->imported_files = done.imported_files;
        stats_out->worldgen_bundles = done.worldgen_bundles;
        stats_out->bytes = done.bytes;
    }
    return 0;
}

int hzr_cpp_assemble_bundle_clean(
    const char* bundle_hzr3,
    const char* client_jar,
    const char* asset_index_json,
    const char* objects_dir,
    const char* out_dir,
    hzr_assembled_stats_t* stats_out,
    char* err_buf,
    size_t err_buf_len)
{
    if (!bundle_hzr3 || !client_jar || !asset_index_json || !objects_dir || !out_dir) {
        hzr::write_c_err("null path argument", err_buf, err_buf_len);
        return -1;
    }
    hzr::Assembled done;
    std::string err;
    if (!hzr::assemble_bundle_clean(bundle_hzr3, client_jar, asset_index_json, objects_dir, out_dir, done, err)) {
        hzr::write_c_err(err, err_buf, err_buf_len);
        return 1;
    }
    if (stats_out) {
        stats_out->unpacked = done.unpacked;
        stats_out->restored_tables = done.restored_tables;
        stats_out->derived_files = done.derived_files;
        stats_out->imported_files = done.imported_files;
        stats_out->worldgen_bundles = done.worldgen_bundles;
        stats_out->bytes = done.bytes;
    }
    return 0;
}

int hzr_cpp_verify_resource_tree(
    const char* out_dir,
    hzr_verified_stats_t* verified_out,
    char* err_buf,
    size_t err_buf_len)
{
    if (!out_dir) {
        hzr::write_c_err("out_dir is null", err_buf, err_buf_len);
        return -1;
    }
    hzr::Verified v;
    std::string err;
    if (!hzr::verify_resource_tree(out_dir, v, err)) {
        hzr::write_c_err(err, err_buf, err_buf_len);
        return 1;
    }
    if (verified_out) {
        verified_out->blocks = v.blocks;
        verified_out->states = v.states;
        verified_out->tables = v.tables;
        verified_out->assets = v.assets;
        verified_out->worldgen = v.worldgen;
    }
    return 0;
}

int hzr_cpp_write_sunrise_manifests_and_compat(
    const char* out_dir,
    const char* minecraft_version,
    char* err_buf,
    size_t err_buf_len)
{
    if (!out_dir) {
        hzr::write_c_err("out_dir is null", err_buf, err_buf_len);
        return -1;
    }
    std::string err;
    if (!hzr::write_sunrise_manifests_and_compat(out_dir, minecraft_version ? minecraft_version : "26.3", err)) {
        hzr::write_c_err(err, err_buf, err_buf_len);
        return 1;
    }
    return 0;
}

int hzr_cpp_forget_shared(const char* out_dir, char* err_buf, size_t err_buf_len) {
    if (!out_dir) {
        hzr::write_c_err("out_dir is null", err_buf, err_buf_len);
        return -1;
    }
    std::string err;
    if (!hzr::forget_shared(out_dir, err)) {
        hzr::write_c_err(err, err_buf, err_buf_len);
        return 1;
    }
    return 0;
}

int hzr_cpp_swap_into_place(
    const char* staging_dir,
    const char* out_dir,
    char* err_buf,
    size_t err_buf_len)
{
    if (!staging_dir || !out_dir) {
        hzr::write_c_err("null path argument", err_buf, err_buf_len);
        return -1;
    }
    std::string err;
    if (!hzr::swap_into_place(staging_dir, out_dir, err)) {
        hzr::write_c_err(err, err_buf, err_buf_len);
        return 1;
    }
    return 0;
}

int hzr_cpp_parse_classfile(
    const uint8_t* data,
    size_t len,
    hzr_class_summary_t* summary_out,
    char* err_buf,
    size_t err_buf_len)
{
    if (!data || !summary_out) {
        hzr::write_c_err("null argument", err_buf, err_buf_len);
        return -1;
    }
    hzr::bytecode::ClassFile cf;
    std::string err;
    if (!hzr::bytecode::parse_classfile(data, len, cf, err)) {
        hzr::write_c_err(err, err_buf, err_buf_len);
        return 1;
    }
    std::memset(summary_out, 0, sizeof(*summary_out));
    summary_out->major_version = cf.major_version;
    summary_out->minor_version = cf.minor_version;
    summary_out->access_flags = cf.access_flags;
    summary_out->constant_pool_count = static_cast<uint16_t>(cf.cp.size());
    summary_out->interfaces_count = static_cast<uint16_t>(cf.interfaces.size());
    summary_out->fields_count = static_cast<uint16_t>(cf.fields.size());
    summary_out->methods_count = static_cast<uint16_t>(cf.methods.size());
    summary_out->attributes_count = cf.attributes_count;
    std::strncpy(summary_out->this_class, cf.this_class.c_str(), sizeof(summary_out->this_class) - 1);
    std::strncpy(summary_out->super_class, cf.super_class.c_str(), sizeof(summary_out->super_class) - 1);
    return 0;
}


int hzr_cpp_pack_tables_dir(
    const char* src_dir,
    const char* minecraft_version,
    const char* out_bundle_path,
    size_t* packed_files_out,
    char* err_buf,
    size_t err_buf_len)
{
    if (!src_dir || !minecraft_version || !out_bundle_path) {
        if (err_buf && err_buf_len > 0) std::snprintf(err_buf, err_buf_len, "%s", "null argument");
        return 1;
    }
    std::string err;
    size_t packed = 0;
    if (!hzr::pack_tables_dir(src_dir, minecraft_version, out_bundle_path, packed, err)) {
        if (err_buf && err_buf_len > 0) std::snprintf(err_buf, err_buf_len, "%s", err.c_str());
        return 1;
    }
    if (packed_files_out) *packed_files_out = packed;
    return 0;
}

} /* extern "C" */
