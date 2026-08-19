#include "pandape/core/PartitionStrategy.hpp"

#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace
{
    struct VisiblePartitionLayout
    {
        // BOOTICE's /DEVICE=<disk>:<partition> syntax is zero-based, matching
        // the supplied cmd files (DATA is :0, EFI is :1 in the normal layout).
        int dataBooticeIndex{};
        int efiBooticeIndex{};
        int efiExBooticeIndex{-1};
    };

    void validateDiskIndex(int diskIndex)
    {
        if (diskIndex < 0)
        {
            throw std::invalid_argument("The physical disk index must be non-negative.");
        }
    }

    void validateLabel(std::wstring_view label, std::wstring_view settingName)
    {
        if (label.empty() || label.find_first_of(L"\"\r\n") != std::wstring_view::npos)
        {
            (void)settingName;
            throw std::invalid_argument("A volume label is empty or contains an invalid character.");
        }
    }

    void ensureSuccess(const pandape::core::CliToolResult& result, std::wstring_view toolName)
    {
        if (!result.succeeded())
        {
            throw std::runtime_error(
                "Partition command failed: " + std::string(toolName.begin(), toolName.end()) +
                " (exit=" + std::to_string(result.exitCode) + ")");
        }
    }

    [[nodiscard]] std::wstring diskpartScript(
        int diskIndex,
        const pandape::core::PartitionSettings& settings,
        bool cleanDisk,
        VisiblePartitionLayout& layout)
    {
        validateLabel(settings.dataVolumeLabel, L"dataVolumeLabel");
        validateLabel(settings.efiVolumeLabel, L"efiVolumeLabel");
        if (settings.enableDualCert)
        {
            validateLabel(settings.efiExVolumeLabel, L"efiExVolumeLabel");
        }

        std::wstring script = L"select disk " + std::to_wstring(diskIndex) + L"\r\n";
        if (cleanDisk)
        {
            script += L"clean\r\nconvert mbr\r\n";
        }

        if (settings.enableDualCert)
        {
            // Dual certificate firmware requires the physical order below. DATA
            // is intentionally created last, unlike the normal shrink layout.
            script += L"create partition primary size=" + std::to_wstring(settings.efiSizeMiB) + L"\r\n";
            script += L"format fs=FAT32 label=\"" + settings.efiVolumeLabel + L"\" quick\r\n";
            script += L"create partition primary size=" + std::to_wstring(settings.efiExSizeMiB) + L"\r\n";
            script += L"format fs=FAT32 label=\"" + settings.efiExVolumeLabel + L"\" quick\r\n";
            script += L"create partition primary\r\n";
            script += L"format fs=NTFS label=\"" + settings.dataVolumeLabel + L"\" quick\r\nassign\r\n";
            layout = VisiblePartitionLayout{2, 0, 1};
        }
        else
        {
            // Equivalent to 全新双分区-diskpart.cmd: create DATA, shrink it,
            // then consume the released space as EFI.
            script += L"create partition primary\r\n";
            script += L"format fs=NTFS label=\"" + settings.dataVolumeLabel + L"\" quick\r\nassign\r\n";
            script += L"select partition 1\r\nshrink desired=" + std::to_wstring(settings.efiSizeMiB) + L"\r\n";
            script += L"create partition primary\r\n";
            script += L"format fs=FAT32 label=\"" + settings.efiVolumeLabel + L"\" quick\r\n";
            layout = VisiblePartitionLayout{0, 1, -1};
        }
        return script + L"exit\r\n";
    }

    [[nodiscard]] std::wstring singlePartitionDiskpartScript(
        int diskIndex,
        const pandape::core::PartitionSettings& settings,
        VisiblePartitionLayout& layout)
    {
        validateLabel(settings.dataVolumeLabel, L"dataVolumeLabel");
        layout = VisiblePartitionLayout{0, -1, -1};
        return L"select disk " + std::to_wstring(diskIndex) + L"\r\n"
            L"clean\r\n"
            L"convert mbr\r\n"
            L"create partition primary\r\n"
            L"format fs=NTFS label=\"" + settings.dataVolumeLabel + L"\" quick\r\n"
            L"assign\r\n"
            L"exit\r\n";
    }

    [[nodiscard]] std::wstring udVisiblePartitionDiskpartScript(
        int diskIndex,
        const pandape::core::PartitionSettings& settings,
        VisiblePartitionLayout& layout)
    {
        validateLabel(settings.dataVolumeLabel, L"dataVolumeLabel");
        validateLabel(settings.efiVolumeLabel, L"efiVolumeLabel");
        if (settings.enableDualCert)
        {
            validateLabel(settings.efiExVolumeLabel, L"efiExVolumeLabel");
        }

        // After fbinst reserves UD, preserve the requested visible order:
        // EFI -> [EFI_EX] -> DATA. BOOTICE moves DATA to first visible later.
        std::wstring script = L"select disk " + std::to_wstring(diskIndex) + L"\r\n";
        script += L"create partition primary size=" + std::to_wstring(settings.efiSizeMiB) + L"\r\n";
        script += L"format fs=FAT32 label=\"" + settings.efiVolumeLabel + L"\" quick\r\n";
        if (settings.enableDualCert)
        {
            script += L"create partition primary size=" + std::to_wstring(settings.efiExSizeMiB) + L"\r\n";
            script += L"format fs=FAT32 label=\"" + settings.efiExVolumeLabel + L"\" quick\r\n";
        }
        script += L"create partition primary\r\n";
        script += L"format fs=NTFS label=\"" + settings.dataVolumeLabel + L"\" quick\r\nassign\r\nexit\r\n";
        layout = settings.enableDualCert ? VisiblePartitionLayout{2, 0, 1}
                                         : VisiblePartitionLayout{1, 0, -1};
        return script;
    }

    void runDiskpart(
        pandape::core::CliToolRunner& runner,
        const pandape::core::PartitionToolPaths& tools,
        std::wstring_view script)
    {
        ensureSuccess(runner.run(tools.diskpartExecutable, {}, script), L"diskpart");
    }

    [[nodiscard]] std::wstring booticeDevice(int diskIndex, int partitionIndex)
    {
        return std::to_wstring(diskIndex) + L":" + std::to_wstring(partitionIndex);
    }

    void runBooticePostProcess(
        pandape::core::CliToolRunner& runner,
        const pandape::core::PartitionToolPaths& tools,
        int diskIndex,
        const VisiblePartitionLayout& layout,
        bool reorderVisiblePartitions)
    {
        if (tools.booticeExecutable.empty())
        {
            throw std::invalid_argument("booticeExecutable is required.");
        }

        const std::wstring disk = std::to_wstring(diskIndex);
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + disk, L"/mbr", L"/install", L"/type=nt60", L"/nodriveletter", L"/quiet"}),
            L"bootice MBR");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, layout.dataBooticeIndex), L"/partitions", L"/activate", L"/quiet"}),
            L"bootice activate DATA");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, layout.dataBooticeIndex), L"/pbr", L"/install", L"/type=bootmgr", L"/nodriveletter", L"/quiet"}),
            L"bootice DATA PBR");
        if (layout.efiBooticeIndex >= 0)
        {
            ensureSuccess(
                runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, layout.efiBooticeIndex), L"/partitions", L"/hide", L"/quiet"}),
                L"bootice hide EFI");
        }
        if (layout.efiExBooticeIndex >= 0)
        {
            ensureSuccess(
                runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, layout.efiExBooticeIndex), L"/partitions", L"/hide", L"/quiet"}),
                L"bootice hide EFI_EX");
        }
        if (reorderVisiblePartitions)
        {
            // Do this last: firstpart changes BOOTICE's partition numbering, so
            // all per-partition commands above must use the original layout.
            ensureSuccess(
                runner.run(tools.booticeExecutable, {L"/DEVICE=" + disk, L"/partitions", L"/firstpart=" + std::to_wstring(layout.dataBooticeIndex), L"/quiet"}),
                L"bootice partition order");
        }
    }
}

namespace pandape::core
{
    SinglePartitionStrategy::SinglePartitionStrategy(
        CliToolRunner& runner,
        PartitionToolPaths tools,
        PartitionSettings settings)
        : m_runner(runner), m_tools(std::move(tools)), m_settings(std::move(settings))
    {
    }

    void SinglePartitionStrategy::Execute(int diskIndex)
    {
        validateDiskIndex(diskIndex);
        VisiblePartitionLayout layout{};
        runDiskpart(m_runner, m_tools, singlePartitionDiskpartScript(diskIndex, m_settings, layout));
        runBooticePostProcess(m_runner, m_tools, diskIndex, layout, false);
    }

    DoublePartitionStrategy::DoublePartitionStrategy(
        CliToolRunner& runner,
        PartitionToolPaths tools,
        PartitionSettings settings)
        : m_runner(runner), m_tools(std::move(tools)), m_settings(std::move(settings))
    {
    }

    void DoublePartitionStrategy::Execute(int diskIndex)
    {
        validateDiskIndex(diskIndex);
        VisiblePartitionLayout layout{};
        runDiskpart(m_runner, m_tools, diskpartScript(diskIndex, m_settings, true, layout));
        runBooticePostProcess(m_runner, m_tools, diskIndex, layout, false);
    }

    TriplePartitionStrategy::TriplePartitionStrategy(
        CliToolRunner& runner,
        PartitionToolPaths tools,
        PartitionSettings settings)
        : m_runner(runner), m_tools(std::move(tools)), m_settings(std::move(settings))
    {
    }

    void TriplePartitionStrategy::Execute(int diskIndex)
    {
        validateDiskIndex(diskIndex);
        if (m_tools.fbinstExecutable.empty() || m_tools.udImage.empty())
        {
            throw std::invalid_argument("fbinstExecutable and udImage are required for the UD strategy.");
        }

        const std::wstring fbinstDisk = L"(hd" + std::to_wstring(diskIndex) + L")";
        ensureSuccess(
            m_runner.run(m_tools.fbinstExecutable, {fbinstDisk, L"format", L"--align"}),
            L"fbinst format UD");
        ensureSuccess(
            m_runner.run(m_tools.fbinstExecutable, {fbinstDisk, L"load", m_tools.udImage}),
            L"fbinst load UD image");

        // fbinst owns the hidden UD area. Do not call diskpart clean after it,
        // otherwise the freshly-created UD partition would be destroyed.
        VisiblePartitionLayout layout{};
        runDiskpart(m_runner, m_tools, udVisiblePartitionDiskpartScript(diskIndex, m_settings, layout));
        runBooticePostProcess(m_runner, m_tools, diskIndex, layout, true);
    }
}
