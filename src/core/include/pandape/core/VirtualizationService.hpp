#pragma once

#include "pandape/core/CliToolRunner.hpp"

#include <string>

namespace pandape::core
{
    enum class BootMode
    {
        Bios,
        Uefi32,
        Uefi64
    };

    struct VirtualizationSettings
    {
        std::wstring qemuExecutable;
        std::wstring uefi32Firmware;
        std::wstring uefi64Firmware;
        std::wstring firmwareDirectory;
        int memoryMiB{512};
    };

    class VirtualizationService final
    {
    public:
        VirtualizationService(CliToolRunner& runner, VirtualizationSettings settings);

        // This call blocks until the QEMU process exits. -snapshot guarantees
        // that the selected physical drive is never persistently modified.
        void StartSimulation(int diskIndex, BootMode bootMode) const;

    private:
        CliToolRunner& m_runner;
        VirtualizationSettings m_settings;
    };
}
