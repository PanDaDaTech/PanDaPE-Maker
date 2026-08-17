#include "pandape/core/UsbDriveService.hpp"

#include <Windows.h>

#include <array>
#include <cwchar>
#include <iomanip>
#include <sstream>
#include <system_error>

namespace
{
    constexpr std::uint64_t bytesPerGib = 1024ULL * 1024ULL * 1024ULL;
}

namespace pandape::core
{
    std::wstring DriveInfo::displayName() const
    {
        std::wostringstream stream;
        stream << rootPath;

        if (!volumeLabel.empty())
        {
            stream << L"  " << volumeLabel;
        }

        stream << L"  (" << std::fixed << std::setprecision(1)
               << static_cast<double>(totalBytes) / static_cast<double>(bytesPerGib)
               << L" GiB)";
        return stream.str();
    }

    std::vector<DriveInfo> UsbDriveService::enumerateRemovableDrives() const
    {
        const DWORD requiredLength = ::GetLogicalDriveStringsW(0, nullptr);
        if (requiredLength == 0)
        {
            throw std::system_error(
                static_cast<int>(::GetLastError()),
                std::system_category(),
                "GetLogicalDriveStringsW failed");
        }

        std::vector<wchar_t> buffer(static_cast<std::size_t>(requiredLength) + 1U, L'\0');
        if (::GetLogicalDriveStringsW(requiredLength, buffer.data()) == 0)
        {
            throw std::system_error(
                static_cast<int>(::GetLastError()),
                std::system_category(),
                "GetLogicalDriveStringsW failed");
        }

        std::vector<DriveInfo> drives;
        for (const wchar_t* root = buffer.data(); *root != L'\0'; root += std::wcslen(root) + 1U)
        {
            if (::GetDriveTypeW(root) != DRIVE_REMOVABLE)
            {
                continue;
            }

            std::array<wchar_t, MAX_PATH + 1> volumeLabel{};
            std::array<wchar_t, MAX_PATH + 1> fileSystem{};
            ::GetVolumeInformationW(
                root,
                volumeLabel.data(),
                static_cast<DWORD>(volumeLabel.size()),
                nullptr,
                nullptr,
                nullptr,
                fileSystem.data(),
                static_cast<DWORD>(fileSystem.size()));

            ULARGE_INTEGER total{};
            ULARGE_INTEGER free{};
            if (!::GetDiskFreeSpaceExW(root, nullptr, &total, &free))
            {
                continue;
            }

            drives.push_back(DriveInfo{
                .rootPath = root,
                .volumeLabel = volumeLabel.data(),
                .fileSystem = fileSystem.data(),
                .totalBytes = total.QuadPart,
                .freeBytes = free.QuadPart,
            });
        }

        return drives;
    }
}
