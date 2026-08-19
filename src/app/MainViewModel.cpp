#include "MainViewModel.hpp"

#include <Windows.h>

#include <array>
#include <stdexcept>

namespace
{
    constexpr wchar_t settingsSection[] = L"Preferences";

    [[nodiscard]] std::wstring joinPath(const std::wstring& directory, const wchar_t* leaf)
    {
        return directory.empty() || directory.back() == L'\\'
            ? directory + leaf
            : directory + L"\\" + leaf;
    }

    [[nodiscard]] std::wstring executableDirectory()
    {
        std::array<wchar_t, 32768> path{};
        const DWORD length = ::GetModuleFileNameW(nullptr, path.data(), static_cast<DWORD>(path.size()));
        if (length == 0 || length >= static_cast<DWORD>(path.size()))
        {
            throw std::runtime_error("Could not determine the executable directory.");
        }

        std::wstring directory{path.data(), length};
        const std::size_t separator = directory.find_last_of(L"\\/");
        if (separator == std::wstring::npos)
        {
            throw std::runtime_error("The executable path is invalid.");
        }
        directory.resize(separator);
        return directory;
    }

    [[nodiscard]] bool directoryExists(const std::wstring& directory)
    {
        const DWORD attributes = ::GetFileAttributesW(directory.c_str());
        return attributes != INVALID_FILE_ATTRIBUTES && (attributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
    }

    [[nodiscard]] std::wstring resolveBinDirectory()
    {
        const std::wstring besideExecutable = joinPath(executableDirectory(), L"Bin");
        if (directoryExists(besideExecutable))
        {
            return besideExecutable;
        }

        std::array<wchar_t, 32768> currentDirectory{};
        const DWORD length = ::GetCurrentDirectoryW(static_cast<DWORD>(currentDirectory.size()), currentDirectory.data());
        if (length > 0 && length < static_cast<DWORD>(currentDirectory.size()))
        {
            const std::wstring developmentDirectory = joinPath(std::wstring{currentDirectory.data(), length}, L"Bin");
            if (directoryExists(developmentDirectory))
            {
                return developmentDirectory;
            }
        }
        return besideExecutable;
    }

    [[nodiscard]] std::wstring settingsFilePath()
    {
        return joinPath(executableDirectory(), L"PanDaPEMaker.ini");
    }

    [[nodiscard]] std::wstring readStringSetting(
        const std::wstring& settingsPath,
        const wchar_t* key,
        const std::wstring& fallback)
    {
        std::array<wchar_t, 128> value{};
        ::GetPrivateProfileStringW(
            settingsSection,
            key,
            fallback.c_str(),
            value.data(),
            static_cast<DWORD>(value.size()),
            settingsPath.c_str());
        return value.data();
    }

    [[nodiscard]] bool fileExists(const std::wstring& path)
    {
        const DWORD attributes = ::GetFileAttributesW(path.c_str());
        return attributes != INVALID_FILE_ATTRIBUTES && (attributes & FILE_ATTRIBUTE_DIRECTORY) == 0;
    }

    [[nodiscard]] DWORD windowsBuildNumber()
    {
        using RtlGetVersionFn = LONG(WINAPI*)(OSVERSIONINFOW*);
        const HMODULE ntdll = ::GetModuleHandleW(L"ntdll.dll");
        const auto rtlGetVersion = ntdll != nullptr
            ? reinterpret_cast<RtlGetVersionFn>(::GetProcAddress(ntdll, "RtlGetVersion"))
            : nullptr;
        if (rtlGetVersion == nullptr)
        {
            return 0;
        }

        OSVERSIONINFOW version{};
        version.dwOSVersionInfoSize = sizeof(version);
        return rtlGetVersion(&version) == 0 ? version.dwBuildNumber : 0;
    }
}

namespace pandape::app
{
    MainViewModel::MainViewModel()
        : m_binDirectory(resolveBinDirectory()), m_settingsPath(settingsFilePath())
    {
        m_preferences.themeMode = static_cast<int>(::GetPrivateProfileIntW(settingsSection, L"ThemeMode", 0, m_settingsPath.c_str()));
        m_preferences.partitionMode = static_cast<int>(::GetPrivateProfileIntW(settingsSection, L"PartitionMode", 1, m_settingsPath.c_str()));
        m_preferences.bootMode = static_cast<int>(::GetPrivateProfileIntW(settingsSection, L"BootMode", 0, m_settingsPath.c_str()));
        m_preferences.enableDualCert = ::GetPrivateProfileIntW(settingsSection, L"EnableDualCert", 0, m_settingsPath.c_str()) != 0;
        m_preferences.volumeLabel = readStringSetting(m_settingsPath, L"VolumeLabel", L"PanDaPE_USB");
    }

    const UserPreferences& MainViewModel::preferences() const noexcept
    {
        return m_preferences;
    }

    void MainViewModel::savePreferences(const UserPreferences& preferences)
    {
        m_preferences = preferences;
        const auto writeInt = [this](const wchar_t* key, int value)
        {
            const std::wstring text = std::to_wstring(value);
            if (!::WritePrivateProfileStringW(settingsSection, key, text.c_str(), m_settingsPath.c_str()))
            {
                throw std::runtime_error("Could not save application preferences.");
            }
        };

        writeInt(L"ThemeMode", m_preferences.themeMode);
        writeInt(L"PartitionMode", m_preferences.partitionMode);
        writeInt(L"BootMode", m_preferences.bootMode);
        writeInt(L"EnableDualCert", m_preferences.enableDualCert ? 1 : 0);
        if (!::WritePrivateProfileStringW(
                settingsSection, L"VolumeLabel", m_preferences.volumeLabel.c_str(), m_settingsPath.c_str()))
        {
            throw std::runtime_error("Could not save the volume-label preference.");
        }
    }

    const std::wstring& MainViewModel::binDirectory() const noexcept
    {
        return m_binDirectory;
    }

    bool MainViewModel::hasPartitionTools() const noexcept
    {
        return hasPartitionTools(partitionEngine(), 1);
    }

    bool MainViewModel::hasPartitionTools(
        pandape::core::PartitionEngine engine,
        int partitionMode) const noexcept
    {
        const pandape::core::PartitionToolPaths tools = partitionTools();
        if (!fileExists(tools.booticeExecutable))
        {
            return false;
        }
        if (engine == pandape::core::PartitionEngine::Gdisk32 && !fileExists(tools.gdisk32Executable))
        {
            return false;
        }
        if (partitionMode == 0)
        {
            return fileExists(tools.fbinstExecutable) && fileExists(tools.fatioExecutable);
        }
        return fileExists(tools.fbinstExecutable) && fileExists(tools.udImage);
    }

    pandape::core::PartitionEngine MainViewModel::partitionEngine() const noexcept
    {
        // DiskPart's shrink/format behavior required by the newer scripts is
        // available from Windows 10 1703 (build 15063). Older systems use the
        // gdisk32 scripts, including XP/2003.
        return windowsBuildNumber() >= 15063
            ? pandape::core::PartitionEngine::Diskpart
            : pandape::core::PartitionEngine::Gdisk32;
    }

    const std::wstring& MainViewModel::partitionToolsError() const noexcept
    {
        static const std::wstring message =
            L"\u672a\u5728 Bin\\tools \u4e2d\u627e\u5230\u5f53\u524d\u7cfb\u7edf\u6240\u9700\u7684 bootice.exe\u3001gdisk32.exe\u3001fbinst.exe \u6216 fatio.exe\u3002";
        return message;
    }

    pandape::core::PartitionToolPaths MainViewModel::partitionTools() const
    {
        const std::wstring tools = joinPath(m_binDirectory, L"tools");
        return pandape::core::PartitionToolPaths{
            .diskpartExecutable = L"diskpart.exe",
            .gdisk32Executable = joinPath(tools, L"gdisk32.exe"),
            .booticeExecutable = joinPath(tools, L"bootice.exe"),
            .fbinstExecutable = joinPath(tools, L"fbinst.exe"),
            .fatioExecutable = joinPath(tools, L"fatio.exe"),
            .udImage = joinPath(tools, L"ud.fba"),
        };
    }

    pandape::core::IsoBuilderSettings MainViewModel::isoBuilderSettings() const
    {
        const std::wstring tools = joinPath(m_binDirectory, L"tools");
        return pandape::core::IsoBuilderSettings{
            .oscdimgExecutable = joinPath(tools, L"oscdimg.exe"),
            .etfsbootPath = joinPath(tools, L"etfsboot.com"),
            .efisysPath = joinPath(tools, L"efisys-2023.bin"),
        };
    }

    pandape::core::LocalModeSettings MainViewModel::localModeSettings() const
    {
        const std::wstring local = joinPath(m_binDirectory, L"local");
        return pandape::core::LocalModeSettings{
            .sourceWim = joinPath(local, L"boot.wim"),
            .sourceSdi = joinPath(local, L"boot.sdi"),
            .sourceNt5Loader = joinPath(local, L"FENPE"),
        };
    }

    pandape::core::VirtualizationSettings MainViewModel::virtualizationSettings() const
    {
        const std::wstring tools = joinPath(m_binDirectory, L"tools");
        return pandape::core::VirtualizationSettings{
            .qemuExecutable = joinPath(tools, L"qemu.exe"),
            .uefi32Firmware = joinPath(tools, L"efi32.bin"),
            .uefi64Firmware = joinPath(tools, L"efi64.bin"),
            .firmwareDirectory = tools,
        };
    }
}
