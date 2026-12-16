cmake_minimum_required(VERSION 3.18)
project(hzr_cpp VERSION 1.0.0 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

set(HZR_CPP_SOURCES
    src/hzr_json.cpp
    src/hzr_crypto.cpp
    src/hzr_nbt.cpp
    src/hzr_zip.cpp
    src/hzr_pack.cpp
    src/hzr_tables.cpp
    src/hzr_classfile.cpp
    src/hzr_device.cpp
)

add_library(hzr_cpp STATIC ${HZR_CPP_SOURCES})
target_include_directories(hzr_cpp
    PUBLIC
        $<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include>
    PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/src
)

if(ANDROID)
    add_library(hzr_cpp_jni SHARED platform/android/hzr_cpp_jni.cpp)
    target_link_libraries(hzr_cpp_jni PRIVATE hzr_cpp log)
endif()

option(HZR_CPP_BUILD_TESTS "Build hzr_cpp unit tests" OFF)
if(HZR_CPP_BUILD_TESTS)
    enable_testing()
    add_executable(test_hzr_cpp tests/test_hzr_cpp.cpp)
    target_include_directories(test_hzr_cpp PRIVATE src)
    target_link_libraries(test_hzr_cpp PRIVATE hzr_cpp)
    add_test(NAME hzr_cpp_tests COMMAND test_hzr_cpp)
endif()
