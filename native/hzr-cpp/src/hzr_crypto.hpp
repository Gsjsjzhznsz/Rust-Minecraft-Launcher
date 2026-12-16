#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

namespace hzr {

/* Lowercase hex SHA-1 digest of `data[0..len]`. */
std::string sha1_hex(const uint8_t* data, size_t len);
inline std::string sha1_hex(const std::vector<uint8_t>& data) {
    return sha1_hex(data.data(), data.size());
}

/* Lowercase hex SHA-256 digest of `data[0..len]`. */
std::string sha256_hex(const uint8_t* data, size_t len);
inline std::string sha256_hex(const std::vector<uint8_t>& data) {
    return sha256_hex(data.data(), data.size());
}

/* RFC 1951 raw DEFLATE decompression (used by both ZIP/JAR and HZR3 blobs). */
bool inflate_raw(
    const uint8_t* src,
    size_t src_len,
    std::vector<uint8_t>& dst,
    size_t expected_hint,
    std::string& err);

} /* namespace hzr */
