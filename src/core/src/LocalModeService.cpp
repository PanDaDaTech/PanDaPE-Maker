#include "pandape/core/LocalModeService.hpp"

#include <Windows.h>
#include <objbase.h>

#include <array>
#include <string>
#include <stdexcept>
#include <utility>
#include <vector>

namespace
{
    constexpr wchar_t stateFileName[] = L"PandapeLocalMode.ini";
    constexpr wchar_t stateSection[] = L"LocalMode";
    constexpr char bootIniBegin[] = "; PanDaPE-Maker Local Mode BEGIN\r\n";
    constexpr char bootIniEnd[] = "; PanDaPE-Maker Local Mode END\r\n";

    [[nodiscard]] DWORD currentWindowsMajor()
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
        return rtlGetVersion(&version) == 0 ? version.dwMajorVersion : 0;
    }

    [[nodiscard]] std::wstring joinPath(const std::wstring& directory, const std::wstring& leaf)
    {
        if (directory.empty())
        {
            return leaf;
        }
        return directory.back() == L'\\' ? directory + leaf : directory + L"\\" + leaf;
    }

    [[nodiscard]] std::wstring fileName(const std::wstring& path)
    {
        const std::size_t separator = path.find_last_of(L"\\/");
        return separator == std::wstring::npos ? path : path.substr(separator + 1U);
    }

    void ensureDirectory(const std::wstring& directory)
    {
        if (::CreateDirectoryW(directory.c_str(), nullptr) || ::GetLastError() == ERROR_ALREADY_EXISTS)
        {
            return;
        }
        throw std::runtime_error("Could not create the local-mode installation directory.");
    }

    void copyRequiredFile(const std::wstring& source, const std::wstring& destination)
    {
        if (source.empty() || !::CopyFileW(source.c_str(), destination.c_str(), FALSE))
        {
            throw std::runtime_error("Could not copy a local-mode boot file.");
        }
    }

    [[nodiscard]] std::wstring makeGuid()
    {
        GUID guid{};
        if (FAILED(::CoCreateGuid(&guid)))
        {
            throw std::runtime_error("Could not generate a BCD identifier.");
        }
        std::array<wchar_t, 40> text{};
        if (::StringFromGUID2(guid, text.data(), static_cast<int>(text.size())) == 0)
        {
            throw std::runtime_error("Could not format a BCD identifier.");
        }
        return text.data();
    }

    [[nodiscard]] std::wstring installDrive(const std::wstring& installDirectory)
    {
        if (installDirectory.size() < 3 || installDirectory[1] != L':')
        {
            throw std::invalid_argument("installDirectory must be an absolute path such as C:\\PanDaPE.");
        }
        return installDirectory.substr(0, 2);
    }

    [[nodiscard]] std::wstring rootRelativePath(const std::wstring& path)
    {
        return path.size() > 2 ? path.substr(2) : L"\\";
    }

    [[nodiscard]] std::string toAnsi(const std::wstring& value)
    {
        if (value.empty())
        {
            return {};
        }
        const int size = ::WideCharToMultiByte(CP_ACP, 0, value.data(), static_cast<int>(value.size()), nullptr, 0, nullptr, nullptr);
        std::string bytes(static_cast<std::size_t>(size), '\0');
        ::WideCharToMultiByte(CP_ACP, 0, value.data(), static_cast<int>(value.size()), bytes.data(), size, nullptr, nullptr);
        return bytes;
    }

    [[nodiscard]] std::string readSmallTextFile(const std::wstring& path)
    {
        HANDLE file = ::CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING, 0, nullptr);
        if (file == INVALID_HANDLE_VALUE)
        {
            throw std::runtime_error("Could not read boot.ini.");
        }
        const DWORD size = ::GetFileSize(file, nullptr);
        std::string content(static_cast<std::size_t>(size), '\0');
        DWORD read{};
        const BOOL success = size == 0 || ::ReadFile(file, content.data(), size, &read, nullptr);
        ::CloseHandle(file);
        if (!success || read != size)
        {
            throw std::runtime_error("Could not read the complete boot.ini file.");
        }
        return content;
    }

    void writeSmallTextFile(const std::wstring& path, const std::string& content)
    {
        HANDLE file = ::CreateFileW(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ, nullptr, CREATE_ALWAYS, 0, nullptr);
        if (file == INVALID_HANDLE_VALUE)
        {
            throw std::runtime_error("Could not update boot.ini.");
        }
        DWORD written{};
        const DWORD size = static_cast<DWORD>(content.size());
        const BOOL success = size == 0 || ::WriteFile(file, content.data(), size, &written, nullptr);
        ::CloseHandle(file);
        if (!success || written != size)
        {
            throw std::runtime_error("Could not write the complete boot.ini file.");
        }
    }

    void updateBootIni(const std::wstring& bootIniPath, const std::string& managedEntry, bool install)
    {
        const DWORD originalAttributes = ::GetFileAttributesW(bootIniPath.c_str());
        if (originalAttributes == INVALID_FILE_ATTRIBUTES)
        {
            throw std::runtime_error("boot.ini was not found.");
        }
        if (!::SetFileAttributesW(
                bootIniPath.c_str(),
                originalAttributes & ~(FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)))
        {
            throw std::runtime_error("Could not update boot.ini attributes.");
        }

        try
        {
            std::string content = readSmallTextFile(bootIniPath);
            const std::string begin{bootIniBegin};
            const std::string end{bootIniEnd};
            const std::size_t beginPosition = content.find(begin);
            if (beginPosition != std::string::npos)
            {
                const std::size_t endPosition = content.find(end, beginPosition);
                if (endPosition != std::string::npos)
                {
                    content.erase(beginPosition, endPosition + end.size() - beginPosition);
                }
            }
            if (install)
            {
                if (!content.empty() && content.back() != '\n')
                {
                    content += "\r\n";
                }
                content += begin;
                content += managedEntry;
                content += "\r\n";
                content += end;
            }
            writeSmallTextFile(bootIniPath, content);
        }
        catch (...)
        {
            (void)::SetFileAttributesW(bootIniPath.c_str(), originalAttributes);
            throw;
        }

        if (!::SetFileAttributesW(bootIniPath.c_str(), originalAttributes))
        {
            throw std::runtime_error("Could not restore boot.ini attributes.");
        }
    }

    void requireSuccess(const pandape::core::CliToolResult& result, const char* operation)
    {
        if (!result.succeeded())
        {
            throw std::runtime_error(std::string{"bcdedit failed while "} + operation +
                " (exit=" + std::to_string(result.exitCode) + ")");
        }
    }

    [[nodiscard]] std::wstring statePath(const pandape::core::LocalModeSettings& settings)
    {
        return joinPath(settings.installDirectory, stateFileName);
    }

    [[nodiscard]] std::wstring readStateValue(const pandape::core::LocalModeSettings& settings, const wchar_t* name)
    {
        std::array<wchar_t, 64> value{};
        ::GetPrivateProfileStringW(stateSection, name, L"", value.data(), static_cast<DWORD>(value.size()), statePath(settings).c_str());
        return value.data();
    }

    void removeBcdEntryBestEffort(
        pandape::core::CliToolRunner& runner,
        const pandape::core::LocalModeSettings& settings,
        const std::wstring& identifier)
    {
        if (!identifier.empty())
        {
            (void)runner.run(settings.bcdeditExecutable, {L"/delete", identifier, L"/cleanup"});
        }
    }

    [[nodiscard]] std::wstring currentWinloadPath(pandape::core::CliToolRunner& runner, const std::wstring& bcdedit)
    {
        const pandape::core::CliToolResult result = runner.run(bcdedit, {L"/enum", L"{current}"});
        if (result.succeeded() && result.output.find(L"winload.efi") != std::wstring::npos)
        {
            return L"\\Windows\\system32\\boot\\winload.efi";
        }
        return L"\\Windows\\system32\\boot\\winload.exe";
    }
}

namespace pandape::core
{
    LocalModeService::LocalModeService(CliToolRunner& runner, LocalModeSettings settings)
        : m_runner(runner), m_settings(std::move(settings))
    {
    }

    void LocalModeService::InstallToLocal()
    {
        const DWORD windowsMajor = currentWindowsMajor();
        if (windowsMajor == 0)
        {
            throw std::runtime_error("Could not determine the Windows version for local mode.");
        }

        if (windowsMajor >= 6)
        {
            if (m_settings.sourceWim.empty() || m_settings.sourceSdi.empty())
            {
                throw std::invalid_argument("sourceWim and sourceSdi are required for NT6 local mode.");
            }

            ensureDirectory(m_settings.installDirectory);
            const std::wstring wimTarget = joinPath(m_settings.installDirectory, fileName(m_settings.sourceWim));
            const std::wstring sdiTarget = joinPath(m_settings.installDirectory, fileName(m_settings.sourceSdi));
            copyRequiredFile(m_settings.sourceWim, wimTarget);
            copyRequiredFile(m_settings.sourceSdi, sdiTarget);

            const std::wstring loaderId = makeGuid();
            const std::wstring ramdiskId = makeGuid();
            const std::wstring drive = installDrive(m_settings.installDirectory);
            const std::wstring ramdiskImage = L"ramdisk=[" + drive + L"]" + rootRelativePath(wimTarget) + L"," + ramdiskId;
            requireSuccess(m_runner.run(m_settings.bcdeditExecutable, {L"/create", ramdiskId, L"/d", m_settings.entryDescription, L"/device"}), "creating ramdisk options");
            requireSuccess(m_runner.run(m_settings.bcdeditExecutable, {L"/create", loaderId, L"/d", m_settings.entryDescription, L"/application", L"osloader"}), "creating the loader entry");
            requireSuccess(m_runner.run(m_settings.bcdeditExecutable, {L"/set", ramdiskId, L"ramdisksdidevice", L"partition=" + drive}), "setting the ramdisk device");
            requireSuccess(m_runner.run(m_settings.bcdeditExecutable, {L"/set", ramdiskId, L"ramdisksdipath", rootRelativePath(sdiTarget)}), "setting the ramdisk SDI path");
            requireSuccess(m_runner.run(m_settings.bcdeditExecutable, {L"/set", loaderId, L"device", ramdiskImage}), "setting the loader device");
            requireSuccess(m_runner.run(m_settings.bcdeditExecutable, {L"/set", loaderId, L"osdevice", ramdiskImage}), "setting the loader OS device");
            requireSuccess(m_runner.run(m_settings.bcdeditExecutable, {L"/set", loaderId, L"inherit", L"{bootloadersettings}"}), "setting loader inheritance");
            requireSuccess(m_runner.run(m_settings.bcdeditExecutable, {L"/set", loaderId, L"systemroot", L"\\Windows"}), "setting the system root");
            requireSuccess(m_runner.run(m_settings.bcdeditExecutable, {L"/set", loaderId, L"path", currentWinloadPath(m_runner, m_settings.bcdeditExecutable)}), "setting the Windows loader path");
            requireSuccess(m_runner.run(m_settings.bcdeditExecutable, {L"/set", loaderId, L"detecthal", L"Yes"}), "enabling HAL detection");
            requireSuccess(m_runner.run(m_settings.bcdeditExecutable, {L"/set", loaderId, L"winpe", L"Yes"}), "enabling WinPE mode");
            requireSuccess(m_runner.run(m_settings.bcdeditExecutable, {L"/displayorder", loaderId, L"/addlast"}), "adding the boot menu entry");

            ::WritePrivateProfileStringW(stateSection, L"LoaderId", loaderId.c_str(), statePath(m_settings).c_str());
            ::WritePrivateProfileStringW(stateSection, L"RamdiskId", ramdiskId.c_str(), statePath(m_settings).c_str());
            return;
        }

        if (m_settings.sourceNt5Loader.empty())
        {
            throw std::invalid_argument("sourceNt5Loader is required for NT5 local mode.");
        }
        copyRequiredFile(m_settings.sourceNt5Loader, m_settings.nt5LoaderTarget);
        const std::string entry = toAnsi(m_settings.nt5LoaderTarget) + std::string{"=\""} +
            toAnsi(m_settings.entryDescription) + "\"";
        updateBootIni(L"C:\\boot.ini", entry, true);
    }

    void LocalModeService::UninstallFromLocal()
    {
        const DWORD windowsMajor = currentWindowsMajor();
        if (windowsMajor == 0)
        {
            throw std::runtime_error("Could not determine the Windows version for local mode.");
        }

        if (windowsMajor >= 6)
        {
            removeBcdEntryBestEffort(m_runner, m_settings, readStateValue(m_settings, L"LoaderId"));
            removeBcdEntryBestEffort(m_runner, m_settings, readStateValue(m_settings, L"RamdiskId"));
            if (!m_settings.sourceWim.empty()) ::DeleteFileW(joinPath(m_settings.installDirectory, fileName(m_settings.sourceWim)).c_str());
            if (!m_settings.sourceSdi.empty()) ::DeleteFileW(joinPath(m_settings.installDirectory, fileName(m_settings.sourceSdi)).c_str());
            ::DeleteFileW(statePath(m_settings).c_str());
            ::RemoveDirectoryW(m_settings.installDirectory.c_str());
            return;
        }

        updateBootIni(L"C:\\boot.ini", {}, false);
        ::DeleteFileW(m_settings.nt5LoaderTarget.c_str());
    }
}
