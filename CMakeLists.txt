cmake_minimum_required(VERSION 3.25)

project(
    PanDaPEMaker
    VERSION 0.2.0
    DESCRIPTION "A Fluent-styled USB boot media maker for Windows XP through Windows 11"
    LANGUAGES CXX
)

if(NOT WIN32)
    message(FATAL_ERROR "PanDaPE Maker is a Windows desktop application.")
endif()

if(NOT MSVC)
    message(FATAL_ERROR "YY-Thunks and VC-LTL require the MSVC-compatible toolchain.")
endif()

if(NOT CMAKE_GENERATOR MATCHES "Visual Studio")
    message(FATAL_ERROR
        "Use a Visual Studio generator so MSBuild can restore YY-Thunks and VC-LTL."
    )
endif()

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")

option(PANDAPE_WARNINGS_AS_ERRORS "Treat compiler warnings as errors" OFF)

add_library(pandape_core STATIC
    src/core/include/pandape/core/CliToolRunner.hpp
    src/core/include/pandape/core/DriveInfo.hpp
    src/core/include/pandape/core/IsoBuilderService.hpp
    src/core/include/pandape/core/LocalModeService.hpp
    src/core/include/pandape/core/PartitionStrategy.hpp
    src/core/include/pandape/core/UsbDriveService.hpp
    src/core/include/pandape/core/VirtualizationService.hpp
    src/core/src/CliToolRunner.cpp
    src/core/src/IsoBuilderService.cpp
    src/core/src/LocalModeService.cpp
    src/core/src/PartitionStrategy.cpp
    src/core/src/UsbDriveService.cpp
    src/core/src/VirtualizationService.cpp
)

target_include_directories(pandape_core
    PUBLIC
        "$<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/src/core/include>"
)

add_executable(PanDaPEMaker WIN32
    src/app/main.cpp
    src/app/MainViewModel.hpp
    src/app/MainViewModel.cpp
    src/app/FluentWindow.hpp
    src/app/FluentWindow.cpp
    src/app/ModernEffects.hpp
    src/app/ModernEffects.cpp
    src/app/PanDaPEMaker.manifest
)

target_link_libraries(PanDaPEMaker
    PRIVATE
        pandape_core
        comctl32
        comdlg32
        gdiplus
        gdi32
        advapi32
        shell32
        user32
        ole32
)

foreach(target pandape_core PanDaPEMaker)
    target_compile_definitions(${target} PRIVATE
        UNICODE
        _UNICODE
        WIN32_LEAN_AND_MEAN
        NOMINMAX
        _WIN32_WINNT=0x0501
        WINVER=0x0501
    )

    target_compile_options(${target} PRIVATE
        /W4
        /permissive-
        /utf-8
        /EHsc
        $<$<BOOL:${PANDAPE_WARNINGS_AS_ERRORS}>:/WX>
    )
endforeach()

target_compile_definitions(PanDaPEMaker PRIVATE
    PANDAPE_VERSION=L"${PROJECT_VERSION}"
)

target_link_options(PanDaPEMaker PRIVATE
    "/MANIFEST:EMBED"
    "/MANIFESTINPUT:${CMAKE_CURRENT_SOURCE_DIR}/src/app/PanDaPEMaker.manifest"
    "/MANIFESTUAC:level='requireAdministrator' uiAccess='false'"
)

# Directory.Build.props injects YY-Thunks 1.2.2 and VC-LTL 5.3.1. The XP
# minimum makes YY-Thunks select YY_Thunks_for_WinXP.obj. Its targets set the
# final PE subsystem to 5.01 for x86 and 5.02 for x64.
set_target_properties(PanDaPEMaker PROPERTIES
    OUTPUT_NAME "PanDaPE-Maker"
    VS_GLOBAL_WindowsTargetPlatformMinVersion "5.1.2600.0"
)

install(TARGETS PanDaPEMaker RUNTIME DESTINATION .)

# The portable distribution is not usable without the boot files and helper
# executables supplied by the project. Preserve the complete directory tree.
install(
    DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}/bin/"
    DESTINATION "Bin"
    USE_SOURCE_PERMISSIONS
)
