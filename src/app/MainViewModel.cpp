#include "MainViewModel.hpp"

#include <Windows.h>
#include <ShlObj.h>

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
        std::array<wchar_t, MAX_PATH> appData{};
        if (FAILED(::SHGetFolderPathW(nullptr, CSIDL_APPDATA | CSIDL_FLAG_CREATE, nullptr, SHGFP_TYPE_CURRENT, appData.data())))
        {
            throw std::runtime_error("Could not determine the application-data directory.");
        }

        const std::wstring directory = joinPath(appData.data(), L"PanDaPE Maker");
        if (!::CreateDirectoryW(directory.c_str(), nullptr) && ::GetLastError() != ERROR_ALREADY_EXISTS)
        {
            throw std::runtime_error("Could not create the application-data directory.");
        }
        return joinPath(directory, L"settings.ini");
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
        const pandape::core::PartitionToolPaths tools = partitionTools();
        return fileExists(tools.booticeExecutable) && fileExists(tools.fbinstExecutable) && fileExists(tools.udImage);
    }

    const std::wstring& MainViewModel::partitionToolsError() const noexcept
    {
        static const std::wstring message =
            L"\u672a\u5728 Bin\\tools \u4e2d\u627e\u5230 bootice.exe\u3001fbinst.exe \u6216 ud.fba\u3002";
        return message;
    }

    pandape::core::PartitionToolPaths MainViewModel::partitionTools() const
    {
        const std::wstring tools = joinPath(m_binDirectory, L"tools");
        return pandape::core::PartitionToolPaths{
            .diskpartExecutable = L"diskpart.exe",
            .booticeExecutable = joinPath(tools, L"bootice.exe"),
            .fbinstExecutable = joinPath(tools, L"fbinst.exe"),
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
