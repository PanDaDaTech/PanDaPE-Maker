#include "pandape/core/PartitionStrategy.hpp"

#include <stdexcept>
#include <initializer_list>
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

    void ensureSuccess(const pandape::core::CliToolResult& result, std::string_view toolName)
    {
        if (!result.succeeded())
        {
            throw std::runtime_error(
                "Partition command failed: " + std::string{toolName} +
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
            const std::uint32_t shrinkMiB = settings.efiSizeMiB + settings.efiExSizeMiB;
            script += L"create partition primary\r\n";
            script += L"format fs=NTFS label=\"" + settings.dataVolumeLabel + L"\" quick\r\nassign\r\n";
            script += L"select partition 1\r\nshrink desired=" + std::to_wstring(shrinkMiB) + L"\r\n";
            script += L"create partition primary size=" + std::to_wstring(settings.efiSizeMiB) + L"\r\n";
            script += L"format fs=FAT32 label=\"" + settings.efiVolumeLabel + L"\" quick\r\n";
            script += L"create partition primary size=" + std::to_wstring(settings.efiExSizeMiB) + L"\r\n";
            script += L"format fs=FAT32 label=\"" + settings.efiExVolumeLabel + L"\" quick\r\n";
            layout = VisiblePartitionLayout{0, 1, 2};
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

    [[nodiscard]] std::wstring triplePartitionDiskpartScript(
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

        std::wstring script = L"select disk " + std::to_wstring(diskIndex) + L"\r\n"
            L"clean\r\nclean\r\n"
            L"create partition primary offset=10240\r\n"
            L"format fs=NTFS label=\"" + settings.dataVolumeLabel + L"\" quick\r\n"
            L"assign\r\n"
            L"select partition 1\r\n"
            L"shrink desired=" + std::to_wstring(settings.efiSizeMiB) + L"\r\n"
            L"create partition primary\r\n"
            L"format fs=FAT32 label=\"" + settings.efiVolumeLabel + L"\" quick\r\n";
        if (settings.enableDualCert)
        {
            script += L"create partition primary size=" + std::to_wstring(settings.efiExSizeMiB) + L"\r\n"
                L"format fs=FAT32 label=\"" + settings.efiExVolumeLabel + L"\" quick\r\n";
        }
        layout = settings.enableDualCert ? VisiblePartitionLayout{0, 1, 2}
                                         : VisiblePartitionLayout{0, 1, -1};
        return script + L"exit\r\n";
    }

    void runDiskpart(
        pandape::core::CliToolRunner& runner,
        const pandape::core::PartitionToolPaths& tools,
        std::wstring_view script)
    {
        ensureSuccess(runner.run(tools.diskpartExecutable, {}, script), "diskpart");
    }

    void requireTool(const std::wstring& path, const char* name)
    {
        if (path.empty())
        {
            throw std::invalid_argument(std::string{name} + " is required.");
        }
    }

    [[nodiscard]] std::wstring gdiskNumber(int diskIndex)
    {
        return std::to_wstring(diskIndex + 1);
    }

    [[nodiscard]] std::wstring booticeDevice(int diskIndex, int partitionIndex)
    {
        return std::to_wstring(diskIndex) + L":" + std::to_wstring(partitionIndex);
    }

    void runGdisk(
        pandape::core::CliToolRunner& runner,
        const pandape::core::PartitionToolPaths& tools,
        int diskIndex,
        std::initializer_list<std::wstring> command,
        const char* operation)
    {
        requireTool(tools.gdisk32Executable, "gdisk32Executable");
        std::vector<std::wstring> arguments;
        arguments.reserve(command.size() + 1U);
        arguments.push_back(gdiskNumber(diskIndex));
        arguments.insert(arguments.end(), command.begin(), command.end());
        ensureSuccess(runner.run(tools.gdisk32Executable, arguments), operation);
    }

    void initializeGdisk(
        pandape::core::CliToolRunner& runner,
        const pandape::core::PartitionToolPaths& tools,
        int diskIndex)
    {
        requireTool(tools.fbinstExecutable, "fbinstExecutable");
        const std::wstring fbinstDisk = L"(hd" + std::to_wstring(diskIndex) + L")";
        ensureSuccess(
            runner.run(tools.fbinstExecutable, {fbinstDisk, L"format", L"--force", L"--raw", L"--fat32", L"--align"}),
            "fbinst raw initialization");
        runGdisk(runner, tools, diskIndex, {L"/del", L"/all"}, "gdisk32 clearing partitions");
    }

    void createGdiskEfi(
        pandape::core::CliToolRunner& runner,
        const pandape::core::PartitionToolPaths& tools,
        int diskIndex,
        const pandape::core::PartitionSettings& settings)
    {
        runGdisk(
            runner,
            tools,
            diskIndex,
            {L"/cre", L"/pri", L"/sz:" + std::to_wstring(settings.efiSizeMiB), L"/for", L"/q",
             L"/v:" + settings.efiVolumeLabel, L"/END"},
            "gdisk32 creating EFI");
        if (settings.enableDualCert)
        {
            runGdisk(
                runner,
                tools,
                diskIndex,
                {L"/cre", L"/pri", L"/sz:" + std::to_wstring(settings.efiExSizeMiB), L"/for", L"/q",
                 L"/v:" + settings.efiExVolumeLabel, L"/y"},
                "gdisk32 creating EFI_EX");
        }
    }

    void executeGdiskSingle(
        pandape::core::CliToolRunner& runner,
        const pandape::core::PartitionToolPaths& tools,
        int diskIndex,
        const pandape::core::PartitionSettings& settings)
    {
        requireTool(tools.fbinstExecutable, "fbinstExecutable");
        requireTool(tools.fatioExecutable, "fatioExecutable");
        requireTool(tools.booticeExecutable, "booticeExecutable");
        const std::wstring fbinstDisk = L"(hd" + std::to_wstring(diskIndex) + L")";
        ensureSuccess(
            runner.run(tools.fbinstExecutable, {fbinstDisk, L"format", L"--force", L"--raw", L"--fat32", L"--align"}),
            "fbinst single-partition format");
        ensureSuccess(
            runner.run(tools.fatioExecutable, {L"label", std::to_wstring(diskIndex), L"1", settings.dataVolumeLabel}),
            "fatio setting volume label");
        const std::wstring disk = std::to_wstring(diskIndex);
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + disk, L"/mbr", L"/install", L"/type=nt60", L"/nodriveletter", L"/quiet"}),
            "bootice MBR");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, 0), L"/partitions", L"/activate", L"/quiet"}),
            "bootice activate DATA");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, 0), L"/pbr", L"/install", L"/type=bootmgr", L"/nodriveletter", L"/quiet"}),
            "bootice DATA PBR");
    }

    void executeGdiskDouble(
        pandape::core::CliToolRunner& runner,
        const pandape::core::PartitionToolPaths& tools,
        int diskIndex,
        const pandape::core::PartitionSettings& settings)
    {
        validateLabel(settings.dataVolumeLabel, L"dataVolumeLabel");
        validateLabel(settings.efiVolumeLabel, L"efiVolumeLabel");
        requireTool(tools.booticeExecutable, "booticeExecutable");
        if (settings.enableDualCert) validateLabel(settings.efiExVolumeLabel, L"efiExVolumeLabel");
        initializeGdisk(runner, tools, diskIndex);
        createGdiskEfi(runner, tools, diskIndex, settings);
        const std::wstring disk = std::to_wstring(diskIndex);
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, 0), L"/partitions", L"/activate", L"/quiet"}),
            "bootice activate EFI");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, 0), L"/pbr", L"/install", L"/type=bootmgr", L"/nodriveletter", L"/quiet"}),
            "bootice EFI PBR");
        runGdisk(
            runner,
            tools,
            diskIndex,
            {L"/cre", L"/pri", L"/for", L"/NTFS", L"/q", L"/v:" + settings.dataVolumeLabel, L"/y"},
            "gdisk32 creating DATA");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + disk, L"/partitions", L"/firstpart=1"}),
            "bootice partition order");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + disk, L"/mbr", L"/install", L"/type=nt60", L"/nodriveletter", L"/quiet"}),
            "bootice MBR");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, 1), L"/partitions", L"/hide", L"/quiet"}),
            "bootice hide EFI");
        if (settings.enableDualCert)
        {
            ensureSuccess(
                runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, 2), L"/partitions", L"/hide", L"/quiet"}),
                "bootice hide EFI_EX");
        }
    }

    void executeGdiskTriple(
        pandape::core::CliToolRunner& runner,
        const pandape::core::PartitionToolPaths& tools,
        int diskIndex,
        const pandape::core::PartitionSettings& settings)
    {
        validateLabel(settings.dataVolumeLabel, L"dataVolumeLabel");
        validateLabel(settings.efiVolumeLabel, L"efiVolumeLabel");
        requireTool(tools.booticeExecutable, "booticeExecutable");
        if (settings.enableDualCert) validateLabel(settings.efiExVolumeLabel, L"efiExVolumeLabel");
        initializeGdisk(runner, tools, diskIndex);
        createGdiskEfi(runner, tools, diskIndex, settings);
        runGdisk(runner, tools, diskIndex, {L"/cre", L"/pri", L"/sz:10", L"/y"}, "gdisk32 reserving UD space");
        runGdisk(
            runner,
            tools,
            diskIndex,
            {L"/cre", L"/pri", L"/for", L"/NTFS", L"/q", L"/v:" + settings.dataVolumeLabel, L"/y"},
            "gdisk32 creating DATA");
        runGdisk(runner, tools, diskIndex, {L"/del", L"/p:1"}, "gdisk32 removing UD reservation");
        const std::wstring disk = std::to_wstring(diskIndex);
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + disk, L"/partitions", L"/firstpart=1"}),
            "bootice first partition");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + disk, L"/partitions", L"/firstpart=2"}),
            "bootice second partition");
        const std::wstring fbinstDisk = L"(hd" + std::to_wstring(diskIndex) + L")";
        ensureSuccess(
            runner.run(tools.fbinstExecutable, {fbinstDisk, L"format", L"--align"}),
            "fbinst format UD");
        ensureSuccess(
            runner.run(tools.fbinstExecutable, {fbinstDisk, L"load", tools.udImage}),
            "fbinst load UD image");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, 0), L"/partitions", L"/activate", L"/quiet"}),
            "bootice activate DATA");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, 1), L"/partitions", L"/hide", L"/quiet"}),
            "bootice hide EFI");
        if (settings.enableDualCert)
        {
            ensureSuccess(
                runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, 2), L"/partitions", L"/hide", L"/quiet"}),
                "bootice hide EFI_EX");
        }
    }

    void runBooticePostProcess(
        pandape::core::CliToolRunner& runner,
        const pandape::core::PartitionToolPaths& tools,
        int diskIndex,
        const VisiblePartitionLayout& layout,
        bool bootEfi,
        bool reorderVisiblePartitions)
    {
        if (tools.booticeExecutable.empty())
        {
            throw std::invalid_argument("booticeExecutable is required.");
        }

        const std::wstring disk = std::to_wstring(diskIndex);
        const int bootPartition = bootEfi ? layout.efiBooticeIndex : layout.dataBooticeIndex;
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + disk, L"/mbr", L"/install", L"/type=nt60", L"/nodriveletter", L"/quiet"}),
            "bootice MBR");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, bootPartition), L"/partitions", L"/activate", L"/quiet"}),
            bootEfi ? "bootice activate EFI" : "bootice activate DATA");
        ensureSuccess(
            runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, bootPartition), L"/pbr", L"/install", L"/type=bootmgr", L"/nodriveletter", L"/quiet"}),
            bootEfi ? "bootice EFI PBR" : "bootice DATA PBR");
        if (layout.efiBooticeIndex >= 0)
        {
            ensureSuccess(
                runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, layout.efiBooticeIndex), L"/partitions", L"/hide", L"/quiet"}),
                "bootice hide EFI");
        }
        if (layout.efiExBooticeIndex >= 0)
        {
            ensureSuccess(
                runner.run(tools.booticeExecutable, {L"/DEVICE=" + booticeDevice(diskIndex, layout.efiExBooticeIndex), L"/partitions", L"/hide", L"/quiet"}),
                "bootice hide EFI_EX");
        }
        if (reorderVisiblePartitions)
        {
            // Do this last: firstpart changes BOOTICE's partition numbering, so
            // all per-partition commands above must use the original layout.
            ensureSuccess(
                runner.run(tools.booticeExecutable, {L"/DEVICE=" + disk, L"/partitions", L"/firstpart=" + std::to_wstring(layout.dataBooticeIndex), L"/quiet"}),
                "bootice partition order");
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
        executeGdiskSingle(m_runner, m_tools, diskIndex, m_settings);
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
        if (m_settings.engine == PartitionEngine::Gdisk32)
        {
            executeGdiskDouble(m_runner, m_tools, diskIndex, m_settings);
            return;
        }
        VisiblePartitionLayout layout{};
        runDiskpart(m_runner, m_tools, diskpartScript(diskIndex, m_settings, true, layout));
        runBooticePostProcess(m_runner, m_tools, diskIndex, layout, true, false);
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

        if (m_settings.engine == PartitionEngine::Gdisk32)
        {
            executeGdiskTriple(m_runner, m_tools, diskIndex, m_settings);
            return;
        }

        VisiblePartitionLayout layout{};
        runDiskpart(m_runner, m_tools, triplePartitionDiskpartScript(diskIndex, m_settings, layout));
        const std::wstring fbinstDisk = L"(hd" + std::to_wstring(diskIndex) + L")";
        ensureSuccess(
            m_runner.run(m_tools.fbinstExecutable, {fbinstDisk, L"format", L"--align"}),
            "fbinst format UD");
        ensureSuccess(
            m_runner.run(m_tools.fbinstExecutable, {fbinstDisk, L"load", m_tools.udImage}),
            "fbinst load UD image");

        runBooticePostProcess(m_runner, m_tools, diskIndex, layout, false, false);
    }
}
