#include "hzr_json.hpp"

#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>

namespace hzr {

namespace {

class JsonParser {
public:
    JsonParser(const char* data, size_t len) : data_(data), len_(len), pos_(0) {}

    bool parse_root(JsonValue& out, std::string& err) {
        skip_ws();
        if (!parse_value(out, err, 0)) return false;
        skip_ws();
        if (pos_ != len_) {
            err = "trailing characters after JSON root at offset " + std::to_string(pos_);
            return false;
        }
        return true;
    }

private:
    const char* data_;
    size_t len_;
    size_t pos_;

    void skip_ws() {
        while (pos_ < len_) {
            char c = data_[pos_];
            if (c == ' ' || c == '\t' || c == '\r' || c == '\n') {
                ++pos_;
            } else {
                break;
            }
        }
    }

    bool parse_value(JsonValue& out, std::string& err, int depth) {
        if (depth > 256) {
            err = "JSON nesting depth exceeded";
            return false;
        }
        skip_ws();
        if (pos_ >= len_) {
            err = "unexpected end of JSON input";
            return false;
        }
        char c = data_[pos_];
        if (c == 'n') return parse_literal("null", JsonValue(nullptr), out, err);
        if (c == 't') return parse_literal("true", JsonValue(true), out, err);
        if (c == 'f') return parse_literal("false", JsonValue(false), out, err);
        if (c == '"') {
            std::string s;
            if (!parse_string(s, err)) return false;
            out = JsonValue(std::move(s));
            return true;
        }
        if (c == '[') return parse_array(out, err, depth + 1);
        if (c == '{') return parse_object(out, err, depth + 1);
        if (c == '-' || (c >= '0' && c <= '9')) return parse_number(out, err);
        err = std::string("unexpected character '") + c + "' at offset " + std::to_string(pos_);
        return false;
    }

    bool parse_literal(const char* lit, JsonValue val, JsonValue& out, std::string& err) {
        size_t n = std::strlen(lit);
        if (pos_ + n > len_ || std::memcmp(data_ + pos_, lit, n) != 0) {
            err = std::string("expected '") + lit + "' at offset " + std::to_string(pos_);
            return false;
        }
        pos_ += n;
        out = std::move(val);
        return true;
    }

    static bool hex_val(char c, uint32_t& out) {
        if (c >= '0' && c <= '9') { out = static_cast<uint32_t>(c - '0'); return true; }
        if (c >= 'a' && c <= 'f') { out = static_cast<uint32_t>(10 + c - 'a'); return true; }
        if (c >= 'A' && c <= 'F') { out = static_cast<uint32_t>(10 + c - 'A'); return true; }
        return false;
    }

    bool parse_hex4(uint32_t& out, std::string& err) {
        if (pos_ + 4 > len_) {
            err = "truncated \\u escape";
            return false;
        }
        uint32_t v = 0;
        for (int i = 0; i < 4; ++i) {
            uint32_t h = 0;
            if (!hex_val(data_[pos_ + i], h)) {
                err = "invalid hex digit in \\u escape";
                return false;
            }
            v = (v << 4) | h;
        }
        pos_ += 4;
        out = v;
        return true;
    }

    static void append_utf8(std::string& s, uint32_t cp) {
        if (cp <= 0x7F) {
            s.push_back(static_cast<char>(cp));
        } else if (cp <= 0x7FF) {
            s.push_back(static_cast<char>(0xC0 | (cp >> 6)));
            s.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
        } else if (cp <= 0xFFFF) {
            s.push_back(static_cast<char>(0xE0 | (cp >> 12)));
            s.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
            s.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
        } else {
            s.push_back(static_cast<char>(0xF0 | (cp >> 18)));
            s.push_back(static_cast<char>(0x80 | ((cp >> 12) & 0x3F)));
            s.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
            s.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
        }
    }

    bool parse_string(std::string& out, std::string& err) {
        if (pos_ >= len_ || data_[pos_] != '"') {
            err = "expected '\"' at offset " + std::to_string(pos_);
            return false;
        }
        ++pos_;
        out.clear();
        while (pos_ < len_) {
            char c = data_[pos_++];
            if (c == '"') return true;
            if (c == '\\') {
                if (pos_ >= len_) {
                    err = "unterminated escape sequence";
                    return false;
                }
                char esc = data_[pos_++];
                switch (esc) {
                    case '"': out.push_back('"'); break;
                    case '\\': out.push_back('\\'); break;
                    case '/': out.push_back('/'); break;
                    case 'b': out.push_back('\b'); break;
                    case 'f': out.push_back('\f'); break;
                    case 'n': out.push_back('\n'); break;
                    case 'r': out.push_back('\r'); break;
                    case 't': out.push_back('\t'); break;
                    case 'u': {
                        uint32_t cp = 0;
                        if (!parse_hex4(cp, err)) return false;
                        if (cp >= 0xD800 && cp <= 0xDBFF) {
                            if (pos_ + 2 <= len_ && data_[pos_] == '\\' && data_[pos_ + 1] == 'u') {
                                pos_ += 2;
                                uint32_t low = 0;
                                if (!parse_hex4(low, err)) return false;
                                if (low >= 0xDC00 && low <= 0xDFFF) {
                                    cp = 0x10000 + (((cp - 0xD800) << 10) | (low - 0xDC00));
                                }
                            }
                        }
                        append_utf8(out, cp);
                        break;
                    }
                    default:
                        err = "invalid escape character in JSON string";
                        return false;
                }
            } else {
                out.push_back(c);
            }
        }
        err = "unterminated JSON string";
        return false;
    }

    bool parse_number(JsonValue& out, std::string& err) {
        size_t start = pos_;
        bool is_float = false;
        if (pos_ < len_ && data_[pos_] == '-') ++pos_;
        if (pos_ >= len_ || data_[pos_] < '0' || data_[pos_] > '9') {
            err = "invalid JSON number at offset " + std::to_string(start);
            return false;
        }
        if (data_[pos_] == '0') {
            ++pos_;
        } else {
            while (pos_ < len_ && data_[pos_] >= '0' && data_[pos_] <= '9') ++pos_;
        }
        if (pos_ < len_ && data_[pos_] == '.') {
            is_float = true;
            ++pos_;
            if (pos_ >= len_ || data_[pos_] < '0' || data_[pos_] > '9') {
                err = "invalid fractional JSON number";
                return false;
            }
            while (pos_ < len_ && data_[pos_] >= '0' && data_[pos_] <= '9') ++pos_;
        }
        if (pos_ < len_ && (data_[pos_] == 'e' || data_[pos_] == 'E')) {
            is_float = true;
            ++pos_;
            if (pos_ < len_ && (data_[pos_] == '+' || data_[pos_] == '-')) ++pos_;
            if (pos_ >= len_ || data_[pos_] < '0' || data_[pos_] > '9') {
                err = "invalid exponent in JSON number";
                return false;
            }
            while (pos_ < len_ && data_[pos_] >= '0' && data_[pos_] <= '9') ++pos_;
        }
        std::string token(data_ + start, pos_ - start);
        if (!is_float) {
            char* endp = nullptr;
            long long v = std::strtoll(token.c_str(), &endp, 10);
            if (endp && *endp == '\0') {
                out = JsonValue(static_cast<int64_t>(v));
                return true;
            }
        }
        char* endp = nullptr;
        double d = std::strtod(token.c_str(), &endp);
        if (!endp || *endp != '\0') {
            err = "failed to parse JSON number: " + token;
            return false;
        }
        out = JsonValue(d);
        return true;
    }

    bool parse_array(JsonValue& out, std::string& err, int depth) {
        ++pos_; /* '[' */
        JsonValue::Array arr;
        skip_ws();
        if (pos_ < len_ && data_[pos_] == ']') {
            ++pos_;
            out = JsonValue(std::move(arr));
            return true;
        }
        while (true) {
            JsonValue elem;
            if (!parse_value(elem, err, depth)) return false;
            arr.push_back(std::move(elem));
            skip_ws();
            if (pos_ >= len_) {
                err = "unterminated JSON array";
                return false;
            }
            if (data_[pos_] == ']') {
                ++pos_;
                out = JsonValue(std::move(arr));
                return true;
            }
            if (data_[pos_] != ',') {
                err = "expected ',' or ']' in JSON array at offset " + std::to_string(pos_);
                return false;
            }
            ++pos_;
        }
    }

    bool parse_object(JsonValue& out, std::string& err, int depth) {
        ++pos_; /* '{' */
        JsonValue::Object obj;
        skip_ws();
        if (pos_ < len_ && data_[pos_] == '}') {
            ++pos_;
            out = JsonValue(std::move(obj));
            return true;
        }
        while (true) {
            skip_ws();
            std::string key;
            if (!parse_string(key, err)) return false;
            skip_ws();
            if (pos_ >= len_ || data_[pos_] != ':') {
                err = "expected ':' in JSON object at offset " + std::to_string(pos_);
                return false;
            }
            ++pos_;
            JsonValue val;
            if (!parse_value(val, err, depth)) return false;
            obj[std::move(key)] = std::move(val);
            skip_ws();
            if (pos_ >= len_) {
                err = "unterminated JSON object";
                return false;
            }
            if (data_[pos_] == '}') {
                ++pos_;
                out = JsonValue(std::move(obj));
                return true;
            }
            if (data_[pos_] != ',') {
                err = "expected ',' or '}' in JSON object at offset " + std::to_string(pos_);
                return false;
            }
            ++pos_;
        }
    }
};

} /* namespace */

void json_escape_string(const std::string& s, std::string& out) {
    out.push_back('"');
    for (unsigned char c : s) {
        switch (c) {
            case '"': out.append("\\\""); break;
            case '\\': out.append("\\\\"); break;
            case '\b': out.append("\\b"); break;
            case '\f': out.append("\\f"); break;
            case '\n': out.append("\\n"); break;
            case '\r': out.append("\\r"); break;
            case '\t': out.append("\\t"); break;
            default:
                if (c < 0x20) {
                    char buf[8];
                    std::snprintf(buf, sizeof(buf), "\\u%04x", static_cast<unsigned>(c));
                    out.append(buf);
                } else {
                    out.push_back(static_cast<char>(c));
                }
                break;
        }
    }
    out.push_back('"');
}

bool JsonValue::parse_from(const char* data, size_t len, std::string& err) {
    JsonParser parser(data, len);
    return parser.parse_root(*this, err);
}

bool JsonValue::parse(const std::string& text, JsonValue& out, std::string& err) {
    return out.parse_from(text.data(), text.size(), err);
}

bool JsonValue::parse(const uint8_t* data, size_t len, JsonValue& out, std::string& err) {
    return out.parse_from(reinterpret_cast<const char*>(data), len, err);
}

void JsonValue::dump_to(std::string& out, bool pretty, int indent) const {
    auto write_indent = [&](int lv) {
        out.push_back('\n');
        out.append(static_cast<size_t>(lv * 2), ' ');
    };
    switch (type_) {
        case Type::Null:
            out.append("null");
            break;
        case Type::Bool:
            out.append(bool_val_ ? "true" : "false");
            break;
        case Type::Int:
            out.append(std::to_string(int_val_));
            break;
        case Type::Double: {
            if (!std::isfinite(double_val_)) {
                out.append("null");
            } else {
                char buf[64];
                std::snprintf(buf, sizeof(buf), "%.17g", double_val_);
                out.append(buf);
            }
            break;
        }
        case Type::String:
            json_escape_string(str_val_, out);
            break;
        case Type::Array:
            out.push_back('[');
            for (size_t i = 0; i < arr_val_.size(); ++i) {
                if (i > 0) out.push_back(',');
                if (pretty) write_indent(indent + 1);
                arr_val_[i].dump_to(out, pretty, indent + 1);
            }
            if (pretty && !arr_val_.empty()) write_indent(indent);
            out.push_back(']');
            break;
        case Type::Object: {
            out.push_back('{');
            bool first = true;
            for (const auto& kv : obj_val_) {
                if (!first) out.push_back(',');
                first = false;
                if (pretty) write_indent(indent + 1);
                json_escape_string(kv.first, out);
                out.push_back(':');
                if (pretty) out.push_back(' ');
                kv.second.dump_to(out, pretty, indent + 1);
            }
            if (pretty && !obj_val_.empty()) write_indent(indent);
            out.push_back('}');
            break;
        }
    }
}

std::string JsonValue::dump(bool pretty) const {
    std::string out;
    out.reserve(256);
    dump_to(out, pretty, 0);
    return out;
}

} /* namespace hzr */
