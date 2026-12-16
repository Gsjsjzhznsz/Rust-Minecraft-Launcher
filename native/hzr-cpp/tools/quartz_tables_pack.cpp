#include "hzr_cpp.h"

#include <iostream>
#include <string>

int main(int argc, char** argv) {
    if (argc != 4) {
        std::cerr << "Usage: quartz-tables-pack <sunrise-prepare-out-dir> <minecraft-version> <out.qzt>\n";
        return 2;
    }
    std::string src_dir = argv[1];
    std::string mc_version = argv[2];
    std::string out_path = argv[3];

    size_t packed_files = 0;
    std::string err;
    if (!hzr::pack_tables_dir(src_dir, mc_version, out_path, packed_files, err)) {
        std::cerr << "quartz-tables-pack failed: " << err << "\n";
        return 1;
    }
    std::cout << "Packed " << packed_files << " derived table files for Minecraft "
              << mc_version << " -> " << out_path << "\n";
    return 0;
}
