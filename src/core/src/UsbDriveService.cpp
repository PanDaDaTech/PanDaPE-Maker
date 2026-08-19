#include "pandape/core/UsbDriveService.hpp"

#include <Windows.h>
#include <winioctl.h>

#include <array>
#include <algorithm>
#include <cwchar>
#include <iomanip>
#include <limits>
#include <set>
#include <sstream>
#include <system_error>
#include <utility>
#include <vector>

namespace
{
    constexpr std::uint64_t bytesPerGib = 1024ULL * 1024ULL * 1024ULL;

    struct UsbDiskInfo
    {
        int physicalDiskIndex{-1};
        std::wstring deviceModel;
    };

    [[nodiscard]] std::wstring trimText(std::wstring value)
    {
        const auto isWhitespace = [](wchar_t character)
        {
            return character == L' ' || character == L'\t' || character == L'\r' || character == L'\n';
        };
        value.erase(value.begin(), std::find_if(value.begin(), value.end(), [&](wchar_t character)
        {
            return !isWhitespace(character);
        }));
        value.erase(std::find_if(value.rbegin(), value.rend(), [&](wchar_t character)
        {
            return !isWhitespace(character);
        }).base(), value.end());
        return value;
    }

    [[nodiscard]] std::wstring ansiText(const char* text)
    {
        if (text == nullptr || *text == '\0')
        {
            return {};
        }
        const int required = ::MultiByteToWideChar(CP_ACP, 0, text, -1, nullptr, 0);
        if (required <= 1)
        {
            return {};
        }
        std::wstring result(static_cast<std::size_t>(required), L'\0');
        if (::MultiByteToWideChar(CP_ACP, 0, text, -1, result.data(), required) == 0)
        {
            return {};
        }
        result.resize(static_cast<std::size_t>(required - 1));
        return trimText(std::move(result));
    }

    [[nodiscard]] const char* descriptorString(const std::vector<BYTE>& buffer, DWORD offset)
    {
        if (offset == 0 || offset >= buffer.size())
        {
            return nullptr;
        }
        const auto* value = reinterpret_cast<const char*>(buffer.data() + offset);
        const std::size_t remaining = buffer.size() - offset;
        return std::find(value, value + remaining, '\0') == value + remaining ? nullptr : value;
    }

    [[nodiscard]] std::wstring deviceModelFromDescriptor(
        const STORAGE_DEVICE_DESCRIPTOR& descriptor,
        const std::vector<BYTE>& buffer)
    {
        const std::wstring vendor = ansiText(descriptorString(buffer, descriptor.VendorIdOffset));
        const std::wstring product = ansiText(descriptorString(buffer, descriptor.ProductIdOffset));
        if (vendor.empty())
        {
            return product;
        }
        if (product.empty() || product == vendor)
        {
            return vendor;
        }
        return vendor + L" " + product;
    }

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

    [[nodiscard]] bool queryUsbDisk(const wchar_t* rootPath, UsbDiskInfo& result)
    {
        result = {};
        result.physicalDiskIndex = physicalDiskIndexForVolume(rootPath);
        if (result.physicalDiskIndex < 0)
        {
            return false;
        }

        const std::wstring physicalPath = L"\\\\.\\PhysicalDrive" +
            std::to_wstring(result.physicalDiskIndex);
        const HANDLE physicalDisk = ::CreateFileW(
            physicalPath.c_str(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            nullptr,
            OPEN_EXISTING,
            0,
            nullptr);
        if (physicalDisk == INVALID_HANDLE_VALUE)
        {
            return false;
        }

        STORAGE_PROPERTY_QUERY query{};
        query.PropertyId = StorageDeviceProperty;
        query.QueryType = PropertyStandardQuery;
        STORAGE_DESCRIPTOR_HEADER header{};
        DWORD bytesReturned{};
        const BOOL headerRead = ::DeviceIoControl(
            physicalDisk,
            IOCTL_STORAGE_QUERY_PROPERTY,
            &query,
            sizeof(query),
            &header,
            sizeof(header),
            &bytesReturned,
            nullptr);
        if (!headerRead || header.Size < sizeof(STORAGE_DEVICE_DESCRIPTOR))
        {
            ::CloseHandle(physicalDisk);
            return false;
        }

        if (header.Size > 1024U * 1024U)
        {
            ::CloseHandle(physicalDisk);
            return false;
        }
        std::vector<BYTE> buffer(header.Size);
        const BOOL descriptorRead = ::DeviceIoControl(
            physicalDisk,
            IOCTL_STORAGE_QUERY_PROPERTY,
            &query,
            sizeof(query),
            buffer.data(),
            static_cast<DWORD>(buffer.size()),
            &bytesReturned,
            nullptr);
        ::CloseHandle(physicalDisk);
        if (!descriptorRead || bytesReturned < sizeof(STORAGE_DEVICE_DESCRIPTOR))
        {
            return false;
        }

        const auto& descriptor = *reinterpret_cast<const STORAGE_DEVICE_DESCRIPTOR*>(buffer.data());
        if (descriptor.BusType != BusTypeUsb)
        {
            return false;
        }
        result.deviceModel = deviceModelFromDescriptor(descriptor, buffer);
        return true;
    }

    [[nodiscard]] std::wstring driveLetter(const wchar_t* root)
    {
        return root != nullptr && root[0] != L'\0' && root[1] == L':'
            ? std::wstring{root, 2}
            : std::wstring{};
    }
}

namespace pandape::core
{
    std::wstring DriveInfo::displayName() const
    {
        std::wostringstream stream;
        const std::wstring displayLabel = !deviceModel.empty()
            ? deviceModel
            : (!volumeLabel.empty() ? volumeLabel : driveLetter(rootPath.c_str()));
        stream << displayLabel;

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
        std::set<int> seenPhysicalDisks;
        for (const wchar_t* root = buffer.data(); *root != L'\0'; root += std::wcslen(root) + 1U)
        {
            const UINT driveType = ::GetDriveTypeW(root);
            if (driveType != DRIVE_REMOVABLE && driveType != DRIVE_FIXED)
            {
                continue;
            }

            UsbDiskInfo usbDisk{};
            if (!queryUsbDisk(root, usbDisk))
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
            if (!seenPhysicalDisks.insert(usbDisk.physicalDiskIndex).second)
            {
                continue;
            }

            drives.push_back(DriveInfo{
                .rootPath = root,
                .deviceModel = std::move(usbDisk.deviceModel),
                .volumeLabel = volumeLabel.data(),
                .fileSystem = fileSystem.data(),
                .physicalDiskIndex = usbDisk.physicalDiskIndex,
                .totalBytes = total.QuadPart,
                .freeBytes = free.QuadPart,
            });
        }

        return drives;
    }
}
