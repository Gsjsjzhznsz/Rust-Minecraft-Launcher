#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

namespace hzr {
namespace bytecode {

struct ConstantPoolEntry {
    uint8_t tag = 0;
    std::string utf8;
    uint16_t index1 = 0;
    uint16_t index2 = 0;
    uint32_t u32 = 0;
    uint64_t u64 = 0;
};

struct MemberInfo {
    uint16_t access_flags = 0;
    std::string name;
    std::string descriptor;
};

struct ClassFile {
    uint16_t minor_version = 0;
    uint16_t major_version = 0;
    uint16_t access_flags = 0;
    std::string this_class;
    std::string super_class;
    std::vector<ConstantPoolEntry> cp;
    std::vector<std::string> interfaces;
    std::vector<MemberInfo> fields;
    std::vector<MemberInfo> methods;
    uint16_t attributes_count = 0;

    std::string cp_utf8(uint16_t idx) const;
    std::string cp_class_name(uint16_t idx) const;
};

bool parse_classfile(const uint8_t* data, size_t len, ClassFile& out, std::string& err);

} /* namespace bytecode */
} /* namespace hzr */
