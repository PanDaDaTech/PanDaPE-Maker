cmake_minimum_required(VERSION 3.25)

project(
    PanDaPEMaker
    VERSION 0.1.0
    DESCRIPTION "A modern WinUI 3 USB boot media maker"
    LANGUAGES CXX
)

if(NOT WIN32)
    message(FATAL_ERROR "PanDaPE Maker is a Windows desktop application.")
endif()

if(NOT MSVC)
    message(FATAL_ERROR "The WinUI 3, YY-Thunks, and VC-LTL integration requires MSVC.")
endif()

if(NOT CMAKE_GENERATOR MATCHES "Visual Studio")
    message(FATAL_ERROR
        "Use a Visual Studio generator so MSBuild can restore the NuGet packages "
        "declared in Directory.Build.props."
    )
endif()

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

# VC-LTL recommends /MT. The NuGet package replaces the normal CRT libraries
# during MSBuild, while this setting keeps every target on one runtime model.
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")

# WinUI 3 / Windows App SDK 1.8 supports Windows 10 version 1809 and newer.
# YY-Thunks remains linked as requested, but cannot lower WinUI 3's OS floor.
set(CMAKE_VS_WINDOWS_TARGET_PLATFORM_MIN_VERSION "10.0.17763.0")

option(PANDAPE_WARNINGS_AS_ERRORS "Treat compiler warnings as errors" OFF)

add_library(pandape_core STATIC
    src/core/include/pandape/core/DriveInfo.hpp
    src/core/include/pandape/core/UsbDriveService.hpp
    src/core/src/UsbDriveService.cpp
)

target_include_directories(pandape_core
    PUBLIC
        "$<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/src/core/include>"
)

target_compile_definitions(pandape_core
    PRIVATE
        UNICODE
        _UNICODE
        WIN32_LEAN_AND_MEAN
        NOMINMAX
        _WIN32_WINNT=0x0601
        WINVER=0x0601
)

target_compile_options(pandape_core PRIVATE
    /W4
    /permissive-
    /utf-8
    /EHsc
    $<$<BOOL:${PANDAPE_WARNINGS_AS_ERRORS}>:/WX>
)

add_executable(PanDaPEWorker
    src/worker/main.cpp
)

target_link_libraries(PanDaPEWorker PRIVATE pandape_core)

target_compile_definitions(PanDaPEWorker PRIVATE
    UNICODE
    _UNICODE
    WIN32_LEAN_AND_MEAN
    NOMINMAX
    _WIN32_WINNT=0x0601
    WINVER=0x0601
)

target_compile_options(PanDaPEWorker PRIVATE
    /W4
    /permissive-
    /utf-8
    /EHsc
    $<$<BOOL:${PANDAPE_WARNINGS_AS_ERRORS}>:/WX>
)

# This helper is the real Windows 7 compatibility boundary. Directory.Build.props
# attaches YY-Thunks 1.2.2 and VC-LTL 5.3.1 to the generated project; the minimum
# version causes YY-Thunks to select YY_Thunks_for_Win7.obj.
set_target_properties(PanDaPEWorker PROPERTIES
    OUTPUT_NAME "PanDaPE-Worker"
    VS_GLOBAL_WindowsTargetPlatformMinVersion "6.1.7601.0"
)

add_executable(PanDaPEMaker WIN32
    src/app/main.cpp
    src/app/PanDaPEMaker.manifest
)

target_link_libraries(PanDaPEMaker
    PRIVATE
        pandape_core
        ole32
        shell32
        user32
)

target_compile_definitions(PanDaPEMaker
    PRIVATE
        UNICODE
        _UNICODE
        WIN32_LEAN_AND_MEAN
        NOMINMAX
        _WIN32_WINNT=0x0A00
        WINVER=0x0A00
        PANDAPE_VERSION=L"${PROJECT_VERSION}"
)

target_compile_options(PanDaPEMaker PRIVATE
    /W4
    /permissive-
    /utf-8
    /EHsc
    /bigobj
    $<$<BOOL:${PANDAPE_WARNINGS_AS_ERRORS}>:/WX>
)

# Merge the elevation request into the linker-generated manifest. Raw-disk
# writing will require administrator privileges when that backend is added.
target_link_options(PanDaPEMaker PRIVATE
    "/MANIFEST:EMBED"
    "/MANIFESTINPUT:${CMAKE_CURRENT_SOURCE_DIR}/src/app/PanDaPEMaker.manifest"
)

# These properties are consumed by Microsoft.WindowsAppSDK's MSBuild targets.
# Package versions themselves are locked in Directory.Build.props.
set_target_properties(PanDaPEMaker PROPERTIES
    OUTPUT_NAME "PanDaPE-Maker"
    VS_GLOBAL_RootNamespace "PanDaPEMaker"
    VS_GLOBAL_UseWinUI "true"
    VS_GLOBAL_WindowsPackageType "None"
    VS_GLOBAL_WindowsAppSDKSelfContained "true"
    VS_GLOBAL_WindowsAppSDKBootstrapInitialize "true"
)

install(TARGETS PanDaPEMaker
    RUNTIME DESTINATION .
)
