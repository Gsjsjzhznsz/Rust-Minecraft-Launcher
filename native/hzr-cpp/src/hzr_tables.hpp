#pragma once

#include "hzr_json.hpp"

#include <cstdint>
#include <map>
#include <string>
#include <vector>

namespace hzr {

namespace facts {

struct Table {
    std::vector<std::string> order;
    std::map<std::string, std::vector<JsonValue::Object>> states;
    bool has_defaults = false;
    std::map<std::string, uint64_t> defaults;
};

bool block_order(const uint8_t* facts_bytes, size_t len, std::vector<std::string>& out, std::string& err);
bool from_model_states(
    const uint8_t* model_states_bytes,
    size_t len,
    std::map<std::string, std::vector<JsonValue::Object>>& out,
    std::string& err);
bool build(const Table& table, JsonValue& out, std::string& err);

} /* namespace facts */

namespace model_states {

bool derive(const uint8_t* facts_bytes, size_t len, JsonValue& out, std::string& err);

bool synthesize_from_blockstates(
    const std::string& blockstates_dir,
    const JsonValue::Object& known,
    JsonValue::Object& added,
    std::vector<std::string>& unsupported,
    std::string& err);

} /* namespace model_states */

namespace gameplay {

bool expand(const uint8_t* compact_bytes, size_t len, JsonValue& out, std::string& err);

} /* namespace gameplay */

namespace worldgen {

bool write_all(
    const std::string& data_root,
    const std::string& out_dir,
    size_t& bundles_written,
    uint64_t& bytes_written,
    std::string& err);

bool block_flags(const uint8_t* facts_bytes, size_t len, JsonValue& out, std::string& err);

} /* namespace worldgen */

} /* namespace hzr */
