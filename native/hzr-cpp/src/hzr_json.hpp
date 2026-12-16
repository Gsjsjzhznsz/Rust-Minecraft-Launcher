#pragma once

#include <cstdint>
#include <type_traits>
#include <map>
#include <string>
#include <vector>

namespace hzr {

class JsonValue {
public:
    enum class Type {
        Null,
        Bool,
        Int,
        Double,
        String,
        Array,
        Object
    };

    using Array = std::vector<JsonValue>;
    using Object = std::map<std::string, JsonValue>;

    JsonValue() : type_(Type::Null) {}
    JsonValue(std::nullptr_t) : type_(Type::Null) {}
    JsonValue(bool b) : type_(Type::Bool), bool_val_(b) {}
    template <typename T, typename std::enable_if<std::is_integral<T>::value && !std::is_same<T, bool>::value, int>::type = 0>
    JsonValue(T i) : type_(Type::Int), int_val_(static_cast<int64_t>(i)) {}
    JsonValue(double d) : type_(Type::Double), double_val_(d) {}
    JsonValue(const char* s) : type_(Type::String), str_val_(s ? s : "") {}
    JsonValue(std::string s) : type_(Type::String), str_val_(std::move(s)) {}
    JsonValue(Array a) : type_(Type::Array), arr_val_(std::move(a)) {}
    JsonValue(Object o) : type_(Type::Object), obj_val_(std::move(o)) {}

    static JsonValue make_array() { return JsonValue(Array{}); }
    static JsonValue make_object() { return JsonValue(Object{}); }

    Type type() const { return type_; }
    bool is_null() const { return type_ == Type::Null; }
    bool is_bool() const { return type_ == Type::Bool; }
    bool is_int() const { return type_ == Type::Int; }
    bool is_number() const { return type_ == Type::Int || type_ == Type::Double; }
    bool is_string() const { return type_ == Type::String; }
    bool is_array() const { return type_ == Type::Array; }
    bool is_object() const { return type_ == Type::Object; }

    bool as_bool() const { return bool_val_; }
    int64_t as_int() const {
        return type_ == Type::Int ? int_val_ : static_cast<int64_t>(double_val_);
    }
    uint64_t as_u64() const {
        return type_ == Type::Int ? static_cast<uint64_t>(int_val_)
                                  : static_cast<uint64_t>(double_val_);
    }
    double as_double() const {
        return type_ == Type::Double ? double_val_ : static_cast<double>(int_val_);
    }
    const std::string& as_string() const { return str_val_; }
    const Array& as_array() const { return arr_val_; }
    Array& as_array() { return arr_val_; }
    const Object& as_object() const { return obj_val_; }
    Object& as_object() { return obj_val_; }

    const JsonValue* get(const std::string& key) const {
        if (type_ != Type::Object) return nullptr;
        auto it = obj_val_.find(key);
        return it == obj_val_.end() ? nullptr : &it->second;
    }

    bool parse_from(const char* data, size_t len, std::string& err);
    static bool parse(const std::string& text, JsonValue& out, std::string& err);
    static bool parse(const uint8_t* data, size_t len, JsonValue& out, std::string& err);

    std::string dump(bool pretty = false) const;
    void dump_to(std::string& out, bool pretty = false, int indent = 0) const;

private:
    Type type_ = Type::Null;
    bool bool_val_ = false;
    int64_t int_val_ = 0;
    double double_val_ = 0.0;
    std::string str_val_;
    Array arr_val_;
    Object obj_val_;
};

void json_escape_string(const std::string& s, std::string& out);

} /* namespace hzr */
