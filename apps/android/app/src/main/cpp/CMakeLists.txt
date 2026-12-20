cmake_minimum_required(VERSION 3.22.1)
project(nectada_audio LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(oboe REQUIRED CONFIG)

add_library(nectada_audio SHARED
    oboe_engine.cpp
    jni_bridge.cpp
)

target_include_directories(nectada_audio PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})

target_compile_options(nectada_audio PRIVATE
    -fno-math-errno
    -fno-trapping-math
    -fvisibility=hidden
    -ffunction-sections
    -fdata-sections
    -flto=thin
    $<$<NOT:$<CONFIG:Debug>>:-DNDEBUG>
)

target_link_libraries(nectada_audio
    oboe::oboe
    log
    android
)

# Ensure 16 KB page-size alignment for Android 15/16 devices + ThinLTO & dead-code stripping
target_link_options(nectada_audio PRIVATE
    "-Wl,-z,max-page-size=16384"
    "-Wl,--gc-sections"
    "-flto=thin"
)
