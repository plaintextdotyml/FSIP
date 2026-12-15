# Builds the C examples against an installed libfsip:
#   scripts/build-c.sh --prefix /opt/fsip
#   cmake -S examples/c -B build-c -DCMAKE_PREFIX_PATH=/opt/fsip && cmake --build build-c
cmake_minimum_required(VERSION 3.16)
project(fsip_examples C)
set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
find_package(fsip 1 CONFIG REQUIRED)
foreach(ex publish_minimal verify_store dpop_roundtrip)
  add_executable(${ex} ${ex}.c)
  target_link_libraries(${ex} PRIVATE fsip::fsip)
  if(CMAKE_C_COMPILER_ID MATCHES "GNU|Clang")
    target_compile_options(${ex} PRIVATE -Wall -Wextra -Werror)
  endif()
endforeach()
