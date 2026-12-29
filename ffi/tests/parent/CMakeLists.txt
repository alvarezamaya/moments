# SPDX-License-Identifier: Apache-2.0

# An external project consuming a private copy of Cargo's artifacts.
cmake_minimum_required(VERSION 3.21)
project(downstream LANGUAGES C)
enable_testing()
set(_ffi "${CMAKE_CURRENT_SOURCE_DIR}/../..")
set(MOMENTS_LIB_DIR "${CMAKE_CURRENT_BINARY_DIR}/original")
set(CARGO_LIB_DIR
    ""
    CACHE PATH "Directory containing the libraries built by Cargo")
if(NOT IS_DIRECTORY "${CARGO_LIB_DIR}")
    message(FATAL_ERROR "Set CARGO_LIB_DIR to Cargo's library output directory")
endif()

# Copy only the files the clients need. A missing binary must fail configuration even when Cargo
# left a dependency file or a previous copy is still present.
set(_artifacts
    "${CARGO_LIB_DIR}/${CMAKE_SHARED_LIBRARY_PREFIX}moments_ffi${CMAKE_SHARED_LIBRARY_SUFFIX}")
if(MSVC)
    list(APPEND _artifacts "${CARGO_LIB_DIR}/moments_ffi.dll.lib")
elseif(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    list(APPEND _artifacts "${CARGO_LIB_DIR}/libmoments_ffi.a")
endif()
file(COPY ${_artifacts} DESTINATION "${MOMENTS_LIB_DIR}")

if(EXISTS "${_ffi}/include/moments.hpp")
    enable_language(CXX)
    set(MOMENTS_BUILD_CPP ON)
endif()
add_subdirectory("${_ffi}" moments)
if(TARGET batch OR TARGET contract)
    message(FATAL_ERROR "The subproject built its own consumers")
endif()

# CI moves the entire directory between building and running the tests. Never add Cargo's directory
# to the search path.
set(CMAKE_RUNTIME_OUTPUT_DIRECTORY_RELEASE "${MOMENTS_LIB_DIR}")
set(CMAKE_BUILD_WITH_INSTALL_RPATH ON)
if(APPLE)
    set(CMAKE_INSTALL_RPATH "@loader_path")
elseif(UNIX)
    set(CMAKE_INSTALL_RPATH "$ORIGIN")
endif()

# Run each linked example from its new directory after relocation.
function(check_link name source library)
    add_executable(${name} "${_ffi}/examples/${source}")
    target_link_libraries(${name} PRIVATE ${library})
    add_test(NAME ${name} COMMAND "${CMAKE_CURRENT_BINARY_DIR}/moved/$<TARGET_FILE_NAME:${name}>")
endfunction()

check_link(c_shared batch.c moments::shared)
target_compile_features(c_shared PRIVATE c_std_11)
if(MOMENTS_BUILD_CPP)
    check_link(cpp_shared batch.cpp moments::cpp)
endif()
if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    check_link(c_static batch.c moments::static)
    target_compile_features(c_static PRIVATE c_std_11)
    if(MOMENTS_BUILD_CPP)
        check_link(cpp_static batch.cpp moments::cpp_static)
    endif()
endif()
