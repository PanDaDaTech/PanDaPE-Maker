#pragma once

#include "pandape/core/DriveInfo.hpp"

#include <vector>

namespace pandape::core
{
    class UsbDriveService final
    {
    public:
        [[nodiscard]] std::vector<DriveInfo> enumerateRemovableDrives() const;
    };
}
