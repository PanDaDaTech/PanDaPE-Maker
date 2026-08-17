#include "pandape/core/UsbDriveService.hpp"

#include <cstdio>
#include <exception>

int wmain()
{
    try
    {
        const pandape::core::UsbDriveService service;
        const auto drives = service.enumerateRemovableDrives();

        for (const auto& drive : drives)
        {
            std::wprintf(
                L"%ls\t%ls\t%ls\t%llu\t%llu\n",
                drive.rootPath.c_str(),
                drive.volumeLabel.c_str(),
                drive.fileSystem.c_str(),
                static_cast<unsigned long long>(drive.totalBytes),
                static_cast<unsigned long long>(drive.freeBytes));
        }
        return 0;
    }
    catch (std::exception const& error)
    {
        std::fprintf(stderr, "PanDaPE worker failed: %s\n", error.what());
        return 1;
    }
}
