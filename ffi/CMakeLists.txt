# SPDX-License-Identifier: Apache-2.0

# Consume the libraries already built by Cargo.
cmake_minimum_required(VERSION 3.21)
project(moments_c LANGUAGES C)

set(MOMENTS_LIB_DIR
    "${CMAKE_CURRENT_SOURCE_DIR}/../target/release"
    CACHE PATH "Directory containing the libraries built by cargo build -p moments-ffi")

if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    find_package(Threads REQUIRED)
    add_library(moments::static STATIC IMPORTED GLOBAL)
    set_target_properties(
        moments::static
        PROPERTIES IMPORTED_LOCATION "${MOMENTS_LIB_DIR}/libmoments_ffi.a"
                   INTERFACE_INCLUDE_DIRECTORIES "${CMAKE_CURRENT_SOURCE_DIR}/include"
                   INTERFACE_LINK_LIBRARIES "Threads::Threads;${CMAKE_DL_LIBS};m")
endif()

add_library(moments::shared SHARED IMPORTED GLOBAL)
set_target_properties(
    moments::shared
    PROPERTIES
        IMPORTED_LOCATION
        "${MOMENTS_LIB_DIR}/${CMAKE_SHARED_LIBRARY_PREFIX}moments_ffi${CMAKE_SHARED_LIBRARY_SUFFIX}"
        INTERFACE_INCLUDE_DIRECTORIES "${CMAKE_CURRENT_SOURCE_DIR}/include")

option(MOMENTS_BUILD_CPP "Enable the C++17 wrapper" OFF)
if(MOMENTS_BUILD_CPP)
    enable_language(CXX)
    add_library(moments::cpp INTERFACE IMPORTED GLOBAL)
    target_compile_features(moments::cpp INTERFACE cxx_std_17)
    target_link_libraries(moments::cpp INTERFACE moments::shared)
    if(TARGET moments::static)
        add_library(moments::cpp_static INTERFACE IMPORTED GLOBAL)
        target_compile_features(moments::cpp_static INTERFACE cxx_std_17)
        target_link_libraries(moments::cpp_static INTERFACE moments::static)
    endif()
endif()

if(MSVC)
    set_property(TARGET moments::shared PROPERTY IMPORTED_IMPLIB
                                                 "${MOMENTS_LIB_DIR}/moments_ffi.dll.lib")
endif()

# Parent projects using add_subdirectory only need the library targets.
if(NOT PROJECT_IS_TOP_LEVEL)
    return()
endif()

enable_testing()

# Build a C or C++ consumer and register it with CTest.
function(add_consumer name source library standard)
    add_executable(${name} ${source})
    target_compile_features(${name} PRIVATE ${standard})
    target_link_libraries(${name} PRIVATE ${library})
    if(WIN32)
        add_custom_command(
            TARGET ${name}
            POST_BUILD
            COMMAND ${CMAKE_COMMAND} -E copy_if_different "$<TARGET_FILE:moments::shared>"
                    "$<TARGET_FILE_DIR:${name}>"
            COMMENT "Copy the moments DLL next to ${name}"
            VERBATIM)
    endif()
    if(MSVC)
        target_compile_options(${name} PRIVATE /W4 /WX)
    else()
        target_compile_options(${name} PRIVATE -Wall -Wextra -Wpedantic -Werror)
    endif()
    add_test(NAME ${name} COMMAND ${name})
endfunction()

add_consumer(batch examples/batch.c moments::shared c_std_11)
add_consumer(contract tests/contract.c moments::shared c_std_11)
if(TARGET moments::static)
    add_consumer(static_contract tests/contract.c moments::static c_std_11)
endif()

if(MOMENTS_BUILD_CPP)
    add_consumer(cpp_batch examples/batch.cpp moments::cpp cxx_std_17)
    add_consumer(cpp_contract tests/contract.cpp moments::cpp cxx_std_17)
    if(TARGET moments::cpp_static)
        add_consumer(static_cpp_contract tests/contract.cpp moments::cpp_static cxx_std_17)
    endif()
endif(MOMENTS_BUILD_CPP)
