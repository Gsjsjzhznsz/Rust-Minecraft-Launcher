#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

namespace hzr {
namespace nbt {

struct Entry {
    std::string name;
    size_t start = 0;
    size_t end = 0;
};

struct KeySpan {
    size_t index = 0;
    std::vector<uint8_t> bytes;
};

constexpr const char* kOcclusionKey = "occlusion";

bool entries(const uint8_t* bytes, size_t len, std::vector<Entry>& out, std::string& err);
inline bool entries(const std::vector<uint8_t>& bytes, std::vector<Entry>& out, std::string& err) {
    return entries(bytes.data(), bytes.size(), out, err);
}

bool strip(
    const std::vector<uint8_t>& bytes,
    std::vector<uint8_t>& stripped,
    std::vector<uint8_t>& blob,
    std::string& err);

bool restore(
    const std::vector<uint8_t>& stripped,
    const std::vector<uint8_t>& blob,
    std::vector<uint8_t>& out,
    std::string& err);

bool strip_key(
    const std::vector<uint8_t>& bytes,
    const std::string& name,
    std::vector<uint8_t>& body,
    KeySpan& span,
    std::string& err);

bool restore_key(
    const std::vector<uint8_t>& body,
    const KeySpan& span,
    std::vector<uint8_t>& out,
    std::string& err);

std::vector<uint8_t> encode_span(const KeySpan& span);
bool decode_span(const std::vector<uint8_t>& bytes, KeySpan& out, std::string& err);

bool occlusion_key(
    const std::vector<uint8_t>& occlusion_file,
    std::vector<uint8_t>& out,
    std::string& err);

} /* namespace nbt */
} /* namespace hzr */
