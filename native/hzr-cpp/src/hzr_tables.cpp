#include "hzr_tables.hpp"

#include <algorithm>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <set>
#include <unordered_set>

namespace fs = std::filesystem;

namespace hzr {

namespace {

bool is_air_block(const std::string& name) {
    return name == "minecraft:air" || name == "minecraft:cave_air" || name == "minecraft:void_air";
}

bool is_always_fluid(const std::string& name) {
    return name == "minecraft:water" ||
           name == "minecraft:lava" ||
           name == "minecraft:seagrass" ||
           name == "minecraft:tall_seagrass" ||
           name == "minecraft:kelp" ||
           name == "minecraft:kelp_plant" ||
           name == "minecraft:bubble_column";
}

bool has_fluid_state(const std::string& name, const JsonValue::Object& state) {
    if (is_always_fluid(name)) return true;
    auto it = state.find("waterlogged");
    return it != state.end() && it->second.is_string() && it->second.as_string() == "true";
}

std::string describe_state(const std::string& name, const JsonValue::Object& state) {
    if (state.empty()) return "Block{" + name + "}";
    std::string out = "Block{" + name + "}[";
    bool first = true;
    for (const auto& kv : state) {
        if (!first) out.push_back(',');
        first = false;
        out.append(kv.first);
        out.push_back('=');
        if (kv.second.is_string()) {
            out.append(kv.second.as_string());
        } else {
            out.append(kv.second.dump(false));
        }
    }
    out.push_back(']');
    return out;
}

JsonValue kind_of_values(const std::vector<std::string>& values) {
    bool all_int = !values.empty();
    std::vector<int64_t> nums;
    nums.reserve(values.size());
    for (const auto& v : values) {
        if (v.empty()) { all_int = false; break; }
        char* endp = nullptr;
        long long n = std::strtoll(v.c_str(), &endp, 10);
        if (!endp || *endp != '\0') { all_int = false; break; }
        nums.push_back(static_cast<int64_t>(n));
    }
    if (all_int && !nums.empty()) {
        std::sort(nums.begin(), nums.end());
        nums.erase(std::unique(nums.begin(), nums.end()), nums.end());
        bool contiguous = true;
        for (size_t i = 1; i < nums.size(); ++i) {
            if (nums[i] != nums[i - 1] + 1) { contiguous = false; break; }
        }
        if (contiguous && (nums.back() - nums.front() + 1 == static_cast<int64_t>(nums.size()))) {
            JsonValue::Array range;
            range.push_back(JsonValue(nums.front()));
            range.push_back(JsonValue(nums.back()));
            JsonValue::Object obj;
            obj["integer"] = JsonValue(std::move(range));
            return JsonValue(std::move(obj));
        }
    }
    std::vector<std::string> sorted = values;
    std::sort(sorted.begin(), sorted.end());
    JsonValue::Array arr;
    arr.reserve(sorted.size());
    for (auto& s : sorted) arr.push_back(JsonValue(std::move(s)));
    JsonValue::Object obj;
    obj["named"] = JsonValue(std::move(arr));
    return JsonValue(std::move(obj));
}

JsonValue schema_of_states(const std::vector<JsonValue::Object>& states) {
    std::map<std::string, std::vector<std::string>> vals;
    for (const auto& st : states) {
        for (const auto& kv : st) {
            if (!kv.second.is_string()) continue;
            auto& list = vals[kv.first];
            if (std::find(list.begin(), list.end(), kv.second.as_string()) == list.end()) {
                list.push_back(kv.second.as_string());
            }
        }
    }
    JsonValue::Object schema;
    for (const auto& kv : vals) {
        schema[kv.first] = kind_of_values(kv.second);
    }
    return JsonValue(std::move(schema));
}

} /* namespace */

/* ============================================================================
 * facts
 * ============================================================================ */
namespace facts {

bool block_order(const uint8_t* facts_bytes, size_t len, std::vector<std::string>& out, std::string& err) {
    out.clear();
    JsonValue root;
    if (!JsonValue::parse(facts_bytes, len, root, err)) {
        err = "facts.json: " + err;
        return false;
    }
    const JsonValue* states = root.get("states");
    if (!states || !states->is_array()) {
        err = "facts.json has no states array";
        return false;
    }
    std::unordered_set<std::string> seen;
    const auto& arr = states->as_array();
    for (size_t i = 0; i < arr.size(); ++i) {
        if (!arr[i].is_array() || arr[i].as_array().empty() || !arr[i].as_array()[0].is_string()) {
            err = "facts.json states[" + std::to_string(i) + "] has no block name";
            return false;
        }
        const std::string& name = arr[i].as_array()[0].as_string();
        if (seen.insert(name).second) {
            out.push_back(name);
        }
    }
    return true;
}

bool from_model_states(
    const uint8_t* model_states_bytes,
    size_t len,
    std::map<std::string, std::vector<JsonValue::Object>>& out,
    std::string& err)
{
    out.clear();
    JsonValue root;
    if (!JsonValue::parse(model_states_bytes, len, root, err)) {
        err = "model-states.json: " + err;
        return false;
    }
    if (!root.is_object()) {
        err = "model-states.json is not an object";
        return false;
    }
    for (const auto& kv : root.as_object()) {
        const JsonValue* states = kv.second.get("states");
        if (!states || !states->is_array()) {
            err = kv.first + ": no states";
            return false;
        }
        std::vector<JsonValue::Object> list;
        list.reserve(states->as_array().size());
        for (const auto& st : states->as_array()) {
            if (!st.is_object()) {
                err = kv.first + ": a state is not an object";
                return false;
            }
            list.push_back(st.as_object());
        }
        out[kv.first] = std::move(list);
    }
    return true;
}

bool build(const Table& table, JsonValue& out, std::string& err) {
    JsonValue::Array states_arr;
    JsonValue::Object defaults_obj;
    uint64_t next_id = 0;
    for (const auto& name : table.order) {
        auto it = table.states.find(name);
        if (it == table.states.end()) {
            err = name + ": no states in the table";
            return false;
        }
        uint64_t def_id = next_id;
        if (table.has_defaults) {
            auto dit = table.defaults.find(name);
            if (dit == table.defaults.end()) {
                err = name + ": no default state in the table";
                return false;
            }
            def_id = dit->second;
        }
        defaults_obj[name] = JsonValue(def_id);
        for (const auto& st : it->second) {
            JsonValue::Object detail;
            detail["id"] = JsonValue(name);
            if (!st.empty()) {
                detail["properties"] = JsonValue(st);
            }
            JsonValue::Array row;
            row.reserve(5);
            row.push_back(JsonValue(name));
            row.push_back(JsonValue(is_air_block(name)));
            row.push_back(JsonValue(has_fluid_state(name, st)));
            row.push_back(JsonValue(describe_state(name, st)));
            row.push_back(JsonValue(std::move(detail)));
            states_arr.push_back(JsonValue(std::move(row)));
            next_id++;
        }
    }
    JsonValue::Object root;
    root["states"] = JsonValue(std::move(states_arr));
    root["defaults"] = JsonValue(std::move(defaults_obj));
    out = JsonValue(std::move(root));
    return true;
}

} /* namespace facts */

/* ============================================================================
 * model_states
 * ============================================================================ */
namespace model_states {

bool derive(const uint8_t* facts_bytes, size_t len, JsonValue& out, std::string& err) {
    JsonValue root;
    if (!JsonValue::parse(facts_bytes, len, root, err)) {
        err = "facts.json: " + err;
        return false;
    }
    const JsonValue* states = root.get("states");
    if (!states || !states->is_array()) {
        err = "facts.json has no states array";
        return false;
    }
    std::vector<std::pair<std::string, std::vector<JsonValue::Object>>> blocks;
    std::map<std::string, size_t> idx;
    const auto& arr = states->as_array();
    for (size_t pos = 0; pos < arr.size(); ++pos) {
        if (!arr[pos].is_array()) {
            err = "facts.json states[" + std::to_string(pos) + "] is not an array";
            return false;
        }
        const auto& row = arr[pos].as_array();
        if (row.empty() || !row[0].is_string()) {
            err = "facts.json states[" + std::to_string(pos) + "] has no block name";
            return false;
        }
        if (row.size() < 5 || !row[4].is_object()) {
            err = "facts.json states[" + std::to_string(pos) + "] has no detail object";
            return false;
        }
        const std::string& name = row[0].as_string();
        JsonValue::Object props;
        const JsonValue* pv = row[4].get("properties");
        if (pv && pv->is_object()) props = pv->as_object();

        auto it = idx.find(name);
        size_t slot = 0;
        if (it == idx.end()) {
            slot = blocks.size();
            idx[name] = slot;
            blocks.emplace_back(name, std::vector<JsonValue::Object>{});
        } else {
            slot = it->second;
        }
        blocks[slot].second.push_back(std::move(props));
    }

    JsonValue::Object result;
    for (auto& blk : blocks) {
        JsonValue::Object entry;
        entry["schema"] = schema_of_states(blk.second);
        JsonValue::Array st_arr;
        st_arr.reserve(blk.second.size());
        for (auto& st : blk.second) st_arr.push_back(JsonValue(std::move(st)));
        entry["states"] = JsonValue(std::move(st_arr));
        result[blk.first] = JsonValue(std::move(entry));
    }
    out = JsonValue(std::move(result));
    return true;
}

bool synthesize_from_blockstates(
    const std::string& blockstates_dir,
    const JsonValue::Object& known,
    JsonValue::Object& added,
    std::vector<std::string>& unsupported,
    std::string& err)
{
    added.clear();
    unsupported.clear();
    std::error_code ec;
    if (!fs::is_directory(blockstates_dir, ec)) {
        err = blockstates_dir + ": blockstates directory missing";
        return false;
    }
    std::vector<fs::path> paths;
    for (const auto& entry : fs::directory_iterator(blockstates_dir, ec)) {
        if (ec) { err = blockstates_dir + ": " + ec.message(); return false; }
        if (entry.is_regular_file(ec) && entry.path().extension() == ".json") {
            paths.push_back(entry.path());
        }
    }
    std::sort(paths.begin(), paths.end());

    for (const auto& p : paths) {
        std::string name = "minecraft:" + p.stem().string();
        if (known.find(name) != known.end()) continue;

        std::ifstream f(p, std::ios::binary);
        if (!f) { unsupported.push_back(name); continue; }
        std::string raw((std::istreambuf_iterator<char>(f)), std::istreambuf_iterator<char>());
        JsonValue doc;
        std::string perr;
        if (!JsonValue::parse(raw, doc, perr)) { unsupported.push_back(name); continue; }
        const JsonValue* variants = doc.get("variants");
        if (!variants || !variants->is_object()) { unsupported.push_back(name); continue; }

        std::map<std::string, std::set<std::string>> props;
        bool bad = false;
        for (const auto& kv : variants->as_object()) {
            const std::string& key = kv.first;
            size_t i = 0;
            while (i < key.size()) {
                size_t comma = key.find(',', i);
                size_t end = (comma == std::string::npos) ? key.size() : comma;
                std::string part = key.substr(i, end - i);
                if (!part.empty()) {
                    size_t eq = part.find('=');
                    if (eq == std::string::npos) {
                        props.clear();
                        bad = true;
                        break;
                    }
                    props[part.substr(0, eq)].insert(part.substr(eq + 1));
                }
                if (comma == std::string::npos) break;
                i = comma + 1;
            }
            if (bad) break;
        }
        bool has_empty_variant = variants->as_object().find("") != variants->as_object().end();
        if (bad || props.size() > 1 || (props.empty() && !has_empty_variant)) {
            unsupported.push_back(name);
            continue;
        }

        JsonValue::Object entry;
        if (props.empty()) {
            entry["schema"] = JsonValue::make_object();
            JsonValue::Array st;
            st.push_back(JsonValue::make_object());
            entry["states"] = JsonValue(std::move(st));
        } else {
            const auto& kv = *props.begin();
            std::vector<std::string> ordered;
            if (kv.second.size() == 2 && kv.second.count("true") && kv.second.count("false")) {
                ordered = {"true", "false"};
            } else {
                ordered.assign(kv.second.begin(), kv.second.end());
            }
            JsonValue::Array st_arr;
            for (const auto& v : ordered) {
                JsonValue::Object s;
                s[kv.first] = JsonValue(v);
                st_arr.push_back(JsonValue(std::move(s)));
            }
            JsonValue::Object schema;
            schema[kv.first] = kind_of_values(ordered);
            entry["schema"] = JsonValue(std::move(schema));
            entry["states"] = JsonValue(std::move(st_arr));
        }
        added[name] = JsonValue(std::move(entry));
    }
    return true;
}

} /* namespace model_states */

/* ============================================================================
 * gameplay
 * ============================================================================ */
namespace gameplay {

bool expand(const uint8_t* compact_bytes, size_t len, JsonValue& out, std::string& err) {
    JsonValue root;
    if (!JsonValue::parse(compact_bytes, len, root, err)) {
        err = "compact: " + err;
        return false;
    }
    auto read_str_vec = [&](const char* key, std::vector<std::string>& dst) -> bool {
        const JsonValue* v = root.get(key);
        if (!v || !v->is_array()) { err = std::string(key) + " is not an array"; return false; }
        dst.reserve(v->as_array().size());
        for (const auto& item : v->as_array()) {
            if (!item.is_string()) { err = std::string(key) + " holds a non-string"; return false; }
            dst.push_back(item.as_string());
        }
        return true;
    };

    std::vector<std::string> fields, constant_fields, varying_fields, blocks;
    if (!read_str_vec("fields", fields)) return false;
    if (!read_str_vec("constant_fields", constant_fields)) return false;
    if (!read_str_vec("varying_fields", varying_fields)) return false;
    if (!read_str_vec("blocks", blocks)) return false;

    const JsonValue* dicts_v = root.get("dictionaries");
    const JsonValue* per_block_v = root.get("per_block");
    const JsonValue* per_state_v = root.get("per_state");
    const JsonValue* bps_v = root.get("blocks_per_state");
    if (!dicts_v || !dicts_v->is_object()) { err = "dictionaries is not an object"; return false; }
    if (!per_block_v || !per_block_v->is_object()) { err = "per_block is not an object"; return false; }
    if (!per_state_v || !per_state_v->is_array()) { err = "per_state is not an array"; return false; }
    if (!bps_v || !bps_v->is_array()) { err = "blocks_per_state is missing"; return false; }

    auto lookup = [&](const std::string& field, size_t index, JsonValue& res) -> bool {
        const JsonValue* dv = dicts_v->get(field);
        if (!dv || !dv->is_array() || index >= dv->as_array().size()) {
            err = field + "[" + std::to_string(index) + "] is out of range";
            return false;
        }
        res = dv->as_array()[index];
        return true;
    };

    const auto& ps = per_state_v->as_array();
    const auto& bps = bps_v->as_array();
    JsonValue::Array states_out;
    states_out.reserve(ps.size());

    for (size_t st = 0; st < ps.size(); ++st) {
        if (!ps[st].is_array()) { err = "a per_state row is not an array"; return false; }
        if (st >= bps.size() || !bps[st].is_number()) { err = "blocks_per_state index missing"; return false; }
        size_t bidx = static_cast<size_t>(bps[st].as_u64());
        if (bidx >= blocks.size()) { err = "a block index is out of range"; return false; }
        const std::string& block = blocks[bidx];
        const JsonValue* cvec = per_block_v->get(block);
        if (!cvec || !cvec->is_array()) { err = "per_block missing entry for " + block; return false; }

        JsonValue::Object obj;
        obj["id"] = JsonValue(st);
        const auto& carr = cvec->as_array();
        for (size_t i = 0; i < constant_fields.size(); ++i) {
            if (i >= carr.size() || !carr[i].is_number()) {
                err = "constant field index out of range";
                return false;
            }
            JsonValue val;
            if (!lookup(constant_fields[i], static_cast<size_t>(carr[i].as_u64()), val)) return false;
            obj[constant_fields[i]] = std::move(val);
        }
        const auto& varr = ps[st].as_array();
        for (size_t i = 0; i < varying_fields.size(); ++i) {
            if (i >= varr.size() || !varr[i].is_number()) {
                err = "varying field index out of range";
                return false;
            }
            JsonValue val;
            if (!lookup(varying_fields[i], static_cast<size_t>(varr[i].as_u64()), val)) return false;
            obj[varying_fields[i]] = std::move(val);
        }
        states_out.push_back(JsonValue(std::move(obj)));
    }

    JsonValue::Object res;
    res["states"] = JsonValue(std::move(states_out));
    out = JsonValue(std::move(res));
    return true;
}

} /* namespace gameplay */

/* ============================================================================
 * worldgen
 * ============================================================================ */
namespace worldgen {

bool write_all(
    const std::string& data_root,
    const std::string& out_dir,
    size_t& bundles_written,
    uint64_t& bytes_written,
    std::string& err)
{
    static constexpr std::pair<const char*, const char*> kBundles[19] = {
        {"noises", "worldgen/noise"},
        {"densities", "worldgen/density_function"},
        {"rules", "worldgen/material_rule"},
        {"conditions", "worldgen/material_condition"},
        {"settings", "worldgen/noise_settings"},
        {"carvers", "worldgen/carver"},
        {"biomes", "worldgen/biome"},
        {"world_presets", "worldgen/world_preset"},
        {"features", "worldgen/feature"},
        {"placed_features", "worldgen/placed_feature"},
        {"state_providers", "worldgen/block_state_provider"},
        {"biome_tags", "tags/worldgen/biome"},
        {"feature_tags", "tags/worldgen/feature"},
        {"block_tags", "tags/block"},
        {"fluid_tags", "tags/fluid"},
        {"processor_lists", "worldgen/processor_list"},
        {"template_pools", "worldgen/template_pool"},
        {"structures", "worldgen/structure"},
        {"structure_sets", "worldgen/structure_set"}
    };

    bundles_written = 0;
    bytes_written = 0;
    fs::path wg_dir = fs::path(out_dir) / "worldgen";
    std::error_code ec;
    fs::create_directories(wg_dir, ec);
    if (ec) { err = wg_dir.string() + ": " + ec.message(); return false; }

    for (const auto& b : kBundles) {
        fs::path base = fs::path(data_root) / "data" / "minecraft" / b.second;
        if (!fs::is_directory(base, ec)) {
            err = base.string() + ": the jar carried no " + b.second;
            return false;
        }
        std::vector<std::pair<std::string, fs::path>> files;
        for (auto it = fs::recursive_directory_iterator(base, ec);
             it != fs::recursive_directory_iterator(); ++it)
        {
            if (ec) { err = base.string() + ": " + ec.message(); return false; }
            if (it->is_regular_file(ec) && it->path().extension() == ".json") {
                fs::path rel = fs::relative(it->path(), base, ec);
                if (ec) { err = it->path().string() + ": " + ec.message(); return false; }
                rel.replace_extension("");
                std::string key = "minecraft:" + rel.generic_string();
                files.emplace_back(std::move(key), it->path());
            }
        }
        std::sort(files.begin(), files.end(),
                  [](const auto& a, const auto& b2) { return a.first < b2.first; });

        JsonValue::Object merged;
        for (const auto& fp : files) {
            std::ifstream in(fp.second, std::ios::binary);
            if (!in) { err = fp.second.string() + ": failed to read"; return false; }
            std::string text((std::istreambuf_iterator<char>(in)), std::istreambuf_iterator<char>());
            merged[fp.first] = JsonValue(std::move(text));
        }

        std::string serialized = JsonValue(std::move(merged)).dump(false);
        fs::path target = wg_dir / (std::string(b.first) + ".json");
        std::ofstream out(target, std::ios::binary | std::ios::trunc);
        if (!out) { err = target.string() + ": failed to write"; return false; }
        out.write(serialized.data(), static_cast<std::streamsize>(serialized.size()));
        if (!out) { err = target.string() + ": write error"; return false; }
        bundles_written++;
        bytes_written += serialized.size();
    }
    return true;
}

bool block_flags(const uint8_t* facts_bytes, size_t len, JsonValue& out, std::string& err) {
    JsonValue root;
    if (!JsonValue::parse(facts_bytes, len, root, err)) {
        err = "facts.json: " + err;
        return false;
    }
    const JsonValue* states = root.get("states");
    if (!states || !states->is_array()) {
        err = "facts.json has no states";
        return false;
    }
    JsonValue::Array flags;
    flags.reserve(states->as_array().size());
    for (size_t i = 0; i < states->as_array().size(); ++i) {
        const auto& row = states->as_array()[i];
        if (!row.is_array() || row.as_array().size() < 3) {
            err = "facts.json states[" + std::to_string(i) + "] is short";
            return false;
        }
        JsonValue::Array pair;
        pair.push_back(row.as_array()[1]);
        pair.push_back(row.as_array()[2]);
        flags.push_back(JsonValue(std::move(pair)));
    }
    out = JsonValue(std::move(flags));
    return true;
}

} /* namespace worldgen */

} /* namespace hzr */
