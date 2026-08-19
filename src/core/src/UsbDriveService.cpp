#include "pandape/core/UsbDriveService.hpp"

#include <Windows.h>
#include <winioctl.h>

#include <array>
#include <cwchar>
#include <iomanip>
#include <limits>
#include <sstream>
#include <system_error>

namespace
{
    constexpr std::uint64_t bytesPerGib = 1024ULL * 1024ULL * 1024ULL;

    [[nodiscard]] int physicalDiskIndexForVolume(const wchar_t* rootPath)
    {
        if (rootPath == nullptr || rootPath[0] == L'\0' || rootPath[1] != L':')
        {
            return -1;
        }

        const std::wstring volumePath = std::wstring{L"\\\\.\\"} + rootPath[0] + L":";
        const HANDLE volume = ::CreateFileW(
            volumePath.c_str(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            nullptr,
            OPEN_EXISTING,
            0,
            nullptr);
        if (volume == INVALID_HANDLE_VALUE)
        {
            return -1;
        }

        STORAGE_DEVICE_NUMBER deviceNumber{};
        DWORD bytesReturned{};
        const BOOL succeeded = ::DeviceIoControl(
            volume,
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            nullptr,
            0,
            &deviceNumber,
            sizeof(deviceNumber),
            &bytesReturned,
            nullptr);
        ::CloseHandle(volume);
        return succeeded && deviceNumber.DeviceNumber <= static_cast<DWORD>(std::numeric_limits<int>::max())
            ? static_cast<int>(deviceNumber.DeviceNumber)
            : -1;
    }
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
                .physicalDiskIndex = physicalDiskIndexForVolume(root),
                .totalBytes = total.QuadPart,
                .freeBytes = free.QuadPart,
            });
        }

        return drives;
    }
}
