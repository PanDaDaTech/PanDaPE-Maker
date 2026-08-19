#pragma once

#include <cstdint>
#include <string>

namespace pandape::core
{
    struct DriveInfo
    {
        std::wstring rootPath;
        std::wstring deviceModel;
        std::wstring volumeLabel;
        std::wstring fileSystem;
        int physicalDiskIndex{-1};
        std::uint64_t totalBytes{};
        std::uint64_t freeBytes{};

        [[nodiscard]] std::wstring displayName() const;
    };
}
