#include "hzr_crypto.hpp"

#include <algorithm>
#include <array>
#include <cstdio>
#include <cstring>

namespace hzr {

namespace {

inline uint32_t rol32(uint32_t v, unsigned bits) {
    return (v << bits) | (v >> (32u - bits));
}

inline uint32_t ror32(uint32_t v, unsigned bits) {
    return (v >> bits) | (v << (32u - bits));
}

std::string to_hex(const uint8_t* bytes, size_t len) {
    static const char kHex[] = "0123456789abcdef";
    std::string out(len * 2, '0');
    for (size_t i = 0; i < len; ++i) {
        out[i * 2] = kHex[bytes[i] >> 4];
        out[i * 2 + 1] = kHex[bytes[i] & 0x0F];
    }
    return out;
}

/* ============================================================================
 * SHA-1 (FIPS 180-4)
 * ============================================================================ */
struct Sha1Ctx {
    uint32_t h[5] = {0x67452301u, 0xEFCDAB89u, 0x98BADCFEu, 0x10325476u, 0xC3D2E1F0u};
    uint64_t total_bits = 0;
    uint8_t buf[64]{};
    size_t buf_len = 0;

    void process_block(const uint8_t block[64]) {
        uint32_t w[80];
        for (int i = 0; i < 16; ++i) {
            w[i] = (static_cast<uint32_t>(block[i * 4]) << 24) |
                   (static_cast<uint32_t>(block[i * 4 + 1]) << 16) |
                   (static_cast<uint32_t>(block[i * 4 + 2]) << 8) |
                   (static_cast<uint32_t>(block[i * 4 + 3]));
        }
        for (int i = 16; i < 80; ++i) {
            w[i] = rol32(w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16], 1);
        }
        uint32_t a = h[0], b = h[1], c = h[2], d = h[3], e = h[4];
        for (int i = 0; i < 80; ++i) {
            uint32_t f = 0, k = 0;
            if (i < 20) {
                f = (b & c) | ((~b) & d);
                k = 0x5A827999u;
            } else if (i < 40) {
                f = b ^ c ^ d;
                k = 0x6ED9EBA1u;
            } else if (i < 60) {
                f = (b & c) | (b & d) | (c & d);
                k = 0x8F1BBCDCu;
            } else {
                f = b ^ c ^ d;
                k = 0xCA62C1D6u;
            }
            uint32_t tmp = rol32(a, 5) + f + e + k + w[i];
            e = d;
            d = c;
            c = rol32(b, 30);
            b = a;
            a = tmp;
        }
        h[0] += a; h[1] += b; h[2] += c; h[3] += d; h[4] += e;
    }

    void update(const uint8_t* data, size_t len) {
        total_bits += static_cast<uint64_t>(len) * 8u;
        size_t i = 0;
        if (buf_len > 0) {
            while (i < len && buf_len < 64) buf[buf_len++] = data[i++];
            if (buf_len == 64) {
                process_block(buf);
                buf_len = 0;
            }
        }
        while (i + 64 <= len) {
            process_block(data + i);
            i += 64;
        }
        while (i < len) buf[buf_len++] = data[i++];
    }

    void finish(uint8_t out[20]) {
        buf[buf_len++] = 0x80;
        if (buf_len > 56) {
            while (buf_len < 64) buf[buf_len++] = 0;
            process_block(buf);
            buf_len = 0;
        }
        while (buf_len < 56) buf[buf_len++] = 0;
        for (int i = 7; i >= 0; --i) {
            buf[56 + (7 - i)] = static_cast<uint8_t>((total_bits >> (i * 8)) & 0xFFu);
        }
        process_block(buf);
        for (int i = 0; i < 5; ++i) {
            out[i * 4] = static_cast<uint8_t>((h[i] >> 24) & 0xFFu);
            out[i * 4 + 1] = static_cast<uint8_t>((h[i] >> 16) & 0xFFu);
            out[i * 4 + 2] = static_cast<uint8_t>((h[i] >> 8) & 0xFFu);
            out[i * 4 + 3] = static_cast<uint8_t>(h[i] & 0xFFu);
        }
    }
};

/* ============================================================================
 * SHA-256 (FIPS 180-4)
 * ============================================================================ */
struct Sha256Ctx {
    uint32_t h[8] = {
        0x6a09e667u, 0xbb67ae85u, 0x3c6ef372u, 0xa54ff53au,
        0x510e527fu, 0x9b05688cu, 0x1f83d9abu, 0x5be0cd19u
    };
    uint64_t total_bits = 0;
    uint8_t buf[64]{};
    size_t buf_len = 0;

    static constexpr uint32_t K[64] = {
        0x428a2f98u, 0x71374491u, 0xb5c0fbcfu, 0xe9b5dba5u, 0x3956c25bu, 0x59f111f1u, 0x923f82a4u, 0xab1c5ed5u,
        0xd807aa98u, 0x12835b01u, 0x243185beu, 0x550c7dc3u, 0x72be5d74u, 0x80deb1feu, 0x9bdc06a7u, 0xc19bf174u,
        0xe49b69c1u, 0xefbe4786u, 0x0fc19dc6u, 0x240ca1ccu, 0x2de92c6fu, 0x4a7484aau, 0x5cb0a9dcu, 0x76f988dau,
        0x983e5152u, 0xa831c66du, 0xb00327c8u, 0xbf597fc7u, 0xc6e00bf3u, 0xd5a79147u, 0x06ca6351u, 0x14292967u,
        0x27b70a85u, 0x2e1b2138u, 0x4d2c6dfcu, 0x53380d13u, 0x650a7354u, 0x766a0abbu, 0x81c2c92eu, 0x92722c85u,
        0xa2bfe8a1u, 0xa81a664bu, 0xc24b8b70u, 0xc76c51a3u, 0xd192e819u, 0xd6990624u, 0xf40e3585u, 0x106aa070u,
        0x19a4c116u, 0x1e376c08u, 0x2748774cu, 0x34b0bcb5u, 0x391c0cb3u, 0x4ed8aa4au, 0x5b9cca4fu, 0x682e6ff3u,
        0x748f82eeu, 0x78a5636fu, 0x84c87814u, 0x8cc70208u, 0x90befffau, 0xa4506cebu, 0xbef9a3f7u, 0xc67178f2u
    };

    void process_block(const uint8_t block[64]) {
        uint32_t w[64];
        for (int i = 0; i < 16; ++i) {
            w[i] = (static_cast<uint32_t>(block[i * 4]) << 24) |
                   (static_cast<uint32_t>(block[i * 4 + 1]) << 16) |
                   (static_cast<uint32_t>(block[i * 4 + 2]) << 8) |
                   (static_cast<uint32_t>(block[i * 4 + 3]));
        }
        for (int i = 16; i < 64; ++i) {
            uint32_t s0 = ror32(w[i - 15], 7) ^ ror32(w[i - 15], 18) ^ (w[i - 15] >> 3);
            uint32_t s1 = ror32(w[i - 2], 17) ^ ror32(w[i - 2], 19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16] + s0 + w[i - 7] + s1;
        }
        uint32_t a = h[0], b = h[1], c = h[2], d = h[3];
        uint32_t e = h[4], f = h[5], g = h[6], hh = h[7];
        for (int i = 0; i < 64; ++i) {
            uint32_t S1 = ror32(e, 6) ^ ror32(e, 11) ^ ror32(e, 25);
            uint32_t ch = (e & f) ^ ((~e) & g);
            uint32_t temp1 = hh + S1 + ch + K[i] + w[i];
            uint32_t S0 = ror32(a, 2) ^ ror32(a, 13) ^ ror32(a, 22);
            uint32_t maj = (a & b) ^ (a & c) ^ (b & c);
            uint32_t temp2 = S0 + maj;
            hh = g; g = f; f = e; e = d + temp1;
            d = c; c = b; b = a; a = temp1 + temp2;
        }
        h[0] += a; h[1] += b; h[2] += c; h[3] += d;
        h[4] += e; h[5] += f; h[6] += g; h[7] += hh;
    }

    void update(const uint8_t* data, size_t len) {
        total_bits += static_cast<uint64_t>(len) * 8u;
        size_t i = 0;
        if (buf_len > 0) {
            while (i < len && buf_len < 64) buf[buf_len++] = data[i++];
            if (buf_len == 64) {
                process_block(buf);
                buf_len = 0;
            }
        }
        while (i + 64 <= len) {
            process_block(data + i);
            i += 64;
        }
        while (i < len) buf[buf_len++] = data[i++];
    }

    void finish(uint8_t out[32]) {
        buf[buf_len++] = 0x80;
        if (buf_len > 56) {
            while (buf_len < 64) buf[buf_len++] = 0;
            process_block(buf);
            buf_len = 0;
        }
        while (buf_len < 56) buf[buf_len++] = 0;
        for (int i = 7; i >= 0; --i) {
            buf[56 + (7 - i)] = static_cast<uint8_t>((total_bits >> (i * 8)) & 0xFFu);
        }
        process_block(buf);
        for (int i = 0; i < 8; ++i) {
            out[i * 4] = static_cast<uint8_t>((h[i] >> 24) & 0xFFu);
            out[i * 4 + 1] = static_cast<uint8_t>((h[i] >> 16) & 0xFFu);
            out[i * 4 + 2] = static_cast<uint8_t>((h[i] >> 8) & 0xFFu);
            out[i * 4 + 3] = static_cast<uint8_t>(h[i] & 0xFFu);
        }
    }
};

constexpr uint32_t Sha256Ctx::K[64];

/* ============================================================================
 * RFC 1951 Raw DEFLATE Inflate Decoder (zero external dependencies)
 * ============================================================================ */
struct BitReader {
    const uint8_t* data;
    size_t len;
    size_t byte_pos = 0;
    uint64_t bit_buf = 0;
    int bit_count = 0;

    void refill() {
        while (bit_count <= 56 && byte_pos < len) {
            bit_buf |= static_cast<uint64_t>(data[byte_pos++]) << bit_count;
            bit_count += 8;
        }
    }

    bool read_bits(int n, uint32_t& out) {
        if (n == 0) { out = 0; return true; }
        refill();
        if (bit_count < n) return false;
        out = static_cast<uint32_t>(bit_buf & ((1ULL << n) - 1ULL));
        bit_buf >>= n;
        bit_count -= n;
        return true;
    }

    void align_byte() {
        int drop = bit_count & 7;
        bit_buf >>= drop;
        bit_count -= drop;
    }

    bool read_aligned_bytes(uint8_t* dst, size_t n) {
        align_byte();
        size_t copied = 0;
        while (copied < n && bit_count >= 8) {
            dst[copied++] = static_cast<uint8_t>(bit_buf & 0xFFu);
            bit_buf >>= 8;
            bit_count -= 8;
        }
        size_t rem = n - copied;
        if (byte_pos + rem > len) return false;
        if (rem > 0) {
            std::memcpy(dst + copied, data + byte_pos, rem);
            byte_pos += rem;
        }
        return true;
    }
};

struct HuffmanTable {
    static constexpr int MAX_BITS = 15;
    std::array<int, MAX_BITS + 1> counts{};
    std::vector<uint16_t> symbols;

    bool build(const uint8_t* lengths, size_t num_syms, std::string& err) {
        counts.fill(0);
        for (size_t i = 0; i < num_syms; ++i) {
            if (lengths[i] > MAX_BITS) {
                err = "invalid Huffman code length";
                return false;
            }
            if (lengths[i] > 0) counts[lengths[i]]++;
        }
        std::array<int, MAX_BITS + 1> offsets{};
        int total = 0;
        int left = 1;
        for (int bits = 1; bits <= MAX_BITS; ++bits) {
            offsets[bits] = total;
            total += counts[bits];
            left = (left << 1) - counts[bits];
            if (left < 0) {
                err = "oversubscribed Huffman tree";
                return false;
            }
        }
        symbols.assign(static_cast<size_t>(total), 0);
        for (size_t sym = 0; sym < num_syms; ++sym) {
            uint8_t l = lengths[sym];
            if (l > 0) {
                symbols[static_cast<size_t>(offsets[l]++)] = static_cast<uint16_t>(sym);
            }
        }
        return true;
    }

    bool decode(BitReader& br, uint16_t& sym_out) const {
        int code = 0;
        int first = 0;
        int index = 0;
        for (int len = 1; len <= MAX_BITS; ++len) {
            uint32_t bit = 0;
            if (!br.read_bits(1, bit)) return false;
            code |= static_cast<int>(bit);
            int count = counts[len];
            if (code - count < first) {
                sym_out = symbols[static_cast<size_t>(index + (code - first))];
                return true;
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        return false;
    }
};

bool decode_huffman_block(
    BitReader& br,
    const HuffmanTable& litlen,
    const HuffmanTable& dist,
    std::vector<uint8_t>& dst,
    std::string& err)
{
    static constexpr uint16_t kLenBase[29] = {
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31,
        35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258
    };
    static constexpr uint8_t kLenExtra[29] = {
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2,
        3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0
    };
    static constexpr uint16_t kDistBase[30] = {
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193,
        257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577
    };
    static constexpr uint8_t kDistExtra[30] = {
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6,
        7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13
    };

    while (true) {
        uint16_t sym = 0;
        if (!litlen.decode(br, sym)) {
            err = "failed to decode literal/length symbol";
            return false;
        }
        if (sym < 256) {
            dst.push_back(static_cast<uint8_t>(sym));
        } else if (sym == 256) {
            return true;
        } else if (sym <= 285) {
            size_t lidx = static_cast<size_t>(sym - 257);
            uint32_t extra = 0;
            if (!br.read_bits(kLenExtra[lidx], extra)) {
                err = "truncated length extra bits";
                return false;
            }
            size_t match_len = static_cast<size_t>(kLenBase[lidx] + extra);
            uint16_t dsym = 0;
            if (!dist.decode(br, dsym) || dsym >= 30) {
                err = "invalid distance symbol";
                return false;
            }
            uint32_t dextra = 0;
            if (!br.read_bits(kDistExtra[dsym], dextra)) {
                err = "truncated distance extra bits";
                return false;
            }
            size_t distance = static_cast<size_t>(kDistBase[dsym] + dextra);
            if (distance == 0 || distance > dst.size()) {
                err = "deflate back-reference out of range";
                return false;
            }
            size_t start = dst.size() - distance;
            dst.reserve(dst.size() + match_len);
            for (size_t i = 0; i < match_len; ++i) {
                dst.push_back(dst[start + i]);
            }
        } else {
            err = "invalid deflate symbol > 285";
            return false;
        }
    }
}

} /* namespace */

std::string sha1_hex(const uint8_t* data, size_t len) {
    Sha1Ctx ctx;
    if (len > 0) ctx.update(data, len);
    uint8_t digest[20];
    ctx.finish(digest);
    return to_hex(digest, 20);
}

std::string sha256_hex(const uint8_t* data, size_t len) {
    Sha256Ctx ctx;
    if (len > 0) ctx.update(data, len);
    uint8_t digest[32];
    ctx.finish(digest);
    return to_hex(digest, 32);
}

bool inflate_raw(
    const uint8_t* src,
    size_t src_len,
    std::vector<uint8_t>& dst,
    size_t expected_hint,
    std::string& err)
{
    dst.clear();
    if (expected_hint > 0 && expected_hint <= (256u << 20)) {
        dst.reserve(expected_hint);
    }
    BitReader br{src, src_len};

    HuffmanTable fixed_litlen;
    HuffmanTable fixed_dist;
    bool fixed_ready = false;

    while (true) {
        uint32_t bfinal = 0, btype = 0;
        if (!br.read_bits(1, bfinal) || !br.read_bits(2, btype)) {
            err = "truncated deflate block header";
            return false;
        }
        if (btype == 0) {
            uint8_t hdr[4];
            if (!br.read_aligned_bytes(hdr, 4)) {
                err = "truncated stored deflate block header";
                return false;
            }
            uint16_t len = static_cast<uint16_t>(hdr[0] | (hdr[1] << 8));
            uint16_t nlen = static_cast<uint16_t>(hdr[2] | (hdr[3] << 8));
            if (static_cast<uint16_t>(~len) != nlen) {
                err = "corrupt stored deflate block length check";
                return false;
            }
            size_t old_size = dst.size();
            dst.resize(old_size + len);
            if (len > 0 && !br.read_aligned_bytes(dst.data() + old_size, len)) {
                err = "truncated stored deflate block payload";
                return false;
            }
        } else if (btype == 1) {
            if (!fixed_ready) {
                uint8_t ll[288];
                for (int i = 0; i <= 143; ++i) ll[i] = 8;
                for (int i = 144; i <= 255; ++i) ll[i] = 9;
                for (int i = 256; i <= 279; ++i) ll[i] = 7;
                for (int i = 280; i <= 287; ++i) ll[i] = 8;
                uint8_t dl[32];
                for (int i = 0; i < 32; ++i) dl[i] = 5;
                if (!fixed_litlen.build(ll, 288, err) || !fixed_dist.build(dl, 32, err)) {
                    return false;
                }
                fixed_ready = true;
            }
            if (!decode_huffman_block(br, fixed_litlen, fixed_dist, dst, err)) {
                return false;
            }
        } else if (btype == 2) {
            uint32_t hlit = 0, hdist = 0, hclen = 0;
            if (!br.read_bits(5, hlit) || !br.read_bits(5, hdist) || !br.read_bits(4, hclen)) {
                err = "truncated dynamic Huffman header";
                return false;
            }
            size_t num_litlen = static_cast<size_t>(hlit + 257);
            size_t num_dist = static_cast<size_t>(hdist + 1);
            size_t num_clen = static_cast<size_t>(hclen + 4);
            if (num_litlen > 286 || num_dist > 30) {
                err = "invalid dynamic Huffman counts";
                return false;
            }
            static constexpr uint8_t kOrder[19] = {
                16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15
            };
            uint8_t clen_lengths[19] = {};
            for (size_t i = 0; i < num_clen; ++i) {
                uint32_t v = 0;
                if (!br.read_bits(3, v)) {
                    err = "truncated code-length alphabet";
                    return false;
                }
                clen_lengths[kOrder[i]] = static_cast<uint8_t>(v);
            }
            HuffmanTable clen_table;
            if (!clen_table.build(clen_lengths, 19, err)) return false;

            std::vector<uint8_t> lengths(num_litlen + num_dist, 0);
            size_t idx = 0;
            while (idx < lengths.size()) {
                uint16_t sym = 0;
                if (!clen_table.decode(br, sym)) {
                    err = "failed decoding dynamic code length";
                    return false;
                }
                if (sym < 16) {
                    lengths[idx++] = static_cast<uint8_t>(sym);
                } else if (sym == 16) {
                    if (idx == 0) { err = "repeat code with no previous length"; return false; }
                    uint32_t rep = 0;
                    if (!br.read_bits(2, rep)) { err = "truncated repeat-16"; return false; }
                    size_t count = static_cast<size_t>(rep + 3);
                    uint8_t prev = lengths[idx - 1];
                    if (idx + count > lengths.size()) { err = "repeat-16 overflow"; return false; }
                    for (size_t j = 0; j < count; ++j) lengths[idx++] = prev;
                } else if (sym == 17) {
                    uint32_t rep = 0;
                    if (!br.read_bits(3, rep)) { err = "truncated repeat-17"; return false; }
                    size_t count = static_cast<size_t>(rep + 3);
                    if (idx + count > lengths.size()) { err = "repeat-17 overflow"; return false; }
                    for (size_t j = 0; j < count; ++j) lengths[idx++] = 0;
                } else if (sym == 18) {
                    uint32_t rep = 0;
                    if (!br.read_bits(7, rep)) { err = "truncated repeat-18"; return false; }
                    size_t count = static_cast<size_t>(rep + 11);
                    if (idx + count > lengths.size()) { err = "repeat-18 overflow"; return false; }
                    for (size_t j = 0; j < count; ++j) lengths[idx++] = 0;
                } else {
                    err = "invalid code-length symbol";
                    return false;
                }
            }
            HuffmanTable dyn_litlen, dyn_dist;
            if (!dyn_litlen.build(lengths.data(), num_litlen, err)) return false;
            if (!dyn_dist.build(lengths.data() + num_litlen, num_dist, err)) return false;
            if (!decode_huffman_block(br, dyn_litlen, dyn_dist, dst, err)) return false;
        } else {
            err = "reserved deflate block type 3";
            return false;
        }

        if (bfinal != 0) break;
    }
    return true;
}

} /* namespace hzr */
