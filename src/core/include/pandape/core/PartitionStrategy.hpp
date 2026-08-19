#pragma once

#include "pandape/core/CliToolRunner.hpp"

#include <cstdint>
#include <string>

namespace pandape::core
{
    enum class PartitionEngine
    {
        Diskpart,
        Gdisk32
    };

    struct PartitionToolPaths
    {
        std::wstring diskpartExecutable{L"diskpart.exe"};
        std::wstring gdisk32Executable;
        std::wstring booticeExecutable;
        std::wstring fbinstExecutable;
        std::wstring fatioExecutable;
        std::wstring udImage;
    };

    // Populate this object from the application configuration file. In
    // particular, dataVolumeLabel is deliberately not hard-coded in a script.
    struct PartitionSettings
    {
        bool enableDualCert{false};
        PartitionEngine engine{PartitionEngine::Diskpart};
        std::uint32_t efiSizeMiB{600};
        std::uint32_t efiExSizeMiB{100};
        std::wstring dataVolumeLabel{L"PanDaPE"};
        std::wstring efiVolumeLabel{L"EFI"};
        std::wstring efiExVolumeLabel{L"EFI_EX"};
    };

    class IPartitionStrategy
    {
    public:
        virtual ~IPartitionStrategy() = default;
        virtual void Execute(int diskIndex) = 0;
    };

    class SinglePartitionStrategy final : public IPartitionStrategy
    {
    public:
        SinglePartitionStrategy(
            CliToolRunner& runner,
            PartitionToolPaths tools,
            PartitionSettings settings);

        void Execute(int diskIndex) override;

    private:
        CliToolRunner& m_runner;
        PartitionToolPaths m_tools;
        PartitionSettings m_settings;
    };

    class DoublePartitionStrategy final : public IPartitionStrategy
    {
    public:
        DoublePartitionStrategy(
            CliToolRunner& runner,
            PartitionToolPaths tools,
            PartitionSettings settings);

        void Execute(int diskIndex) override;

    private:
        CliToolRunner& m_runner;
        PartitionToolPaths m_tools;
        PartitionSettings m_settings;
    };

    class TriplePartitionStrategy final : public IPartitionStrategy
    {
    public:
        TriplePartitionStrategy(
            CliToolRunner& runner,
            PartitionToolPaths tools,
            PartitionSettings settings);

        void Execute(int diskIndex) override;

    private:
        CliToolRunner& m_runner;
        PartitionToolPaths m_tools;
        PartitionSettings m_settings;
    };
}
