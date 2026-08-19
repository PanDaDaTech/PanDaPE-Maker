#include "pandape/core/VirtualizationService.hpp"

#include <stdexcept>
#include <utility>
#include <vector>

namespace pandape::core
{
    VirtualizationService::VirtualizationService(CliToolRunner& runner, VirtualizationSettings settings)
        : m_runner(runner), m_settings(std::move(settings))
    {
    }

    void VirtualizationService::StartSimulation(int diskIndex, BootMode bootMode) const
    {
        if (diskIndex < 0 || m_settings.qemuExecutable.empty())
        {
            throw std::invalid_argument("A non-negative disk index and qemuExecutable are required.");
        }

        std::vector<std::wstring> arguments{
            L"-m", std::to_wstring(m_settings.memoryMiB),
            L"-hda", L"\\\\.\\PhysicalDrive" + std::to_wstring(diskIndex),
            L"-localtime", L"-snapshot"};
        if (!m_settings.firmwareDirectory.empty())
        {
            arguments.insert(arguments.begin(), {L"-L", m_settings.firmwareDirectory});
        }

        switch (bootMode)
        {
        case BootMode::Bios:
            arguments.insert(arguments.end(), {L"-vga", L"std"});
            break;
        case BootMode::Uefi32:
            if (m_settings.uefi32Firmware.empty())
            {
                throw std::invalid_argument("uefi32Firmware is required for UEFI32 simulation.");
            }
            arguments.insert(arguments.end(), {L"-bios", m_settings.uefi32Firmware});
            break;
        case BootMode::Uefi64:
            if (m_settings.uefi64Firmware.empty())
            {
                throw std::invalid_argument("uefi64Firmware is required for UEFI64 simulation.");
            }
            arguments.insert(arguments.end(), {L"-bios", m_settings.uefi64Firmware});
            break;
        }

        const CliToolResult result = m_runner.run(m_settings.qemuExecutable, arguments);
        if (!result.succeeded())
        {
            throw std::runtime_error("QEMU simulation failed (exit=" + std::to_string(result.exitCode) + ")");
        }
    }
}
