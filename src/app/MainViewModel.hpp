#pragma once

#include "pandape/core/IsoBuilderService.hpp"
#include "pandape/core/LocalModeService.hpp"
#include "pandape/core/PartitionStrategy.hpp"
#include "pandape/core/VirtualizationService.hpp"

#include <string>

namespace pandape::app
{
    struct UserPreferences
    {
        int themeMode{};
        int partitionMode{1};
        int bootMode{};
        bool enableDualCert{false};
        std::wstring volumeLabel{L"PanDaPE_USB"};
    };

    // Keeps all deployment-sensitive paths in one place. The installed layout
    // is <PanDaPE-Maker.exe directory>\\Bin\\tools\\... .
    class MainViewModel final
    {
    public:
        MainViewModel();

        [[nodiscard]] const UserPreferences& preferences() const noexcept;
        void savePreferences(const UserPreferences& preferences);

        [[nodiscard]] const std::wstring& binDirectory() const noexcept;
        [[nodiscard]] bool hasPartitionTools() const noexcept;
        [[nodiscard]] bool hasPartitionTools(
            pandape::core::PartitionEngine engine,
            int partitionMode) const noexcept;
        [[nodiscard]] const std::wstring& partitionToolsError() const noexcept;
        [[nodiscard]] pandape::core::PartitionEngine partitionEngine() const noexcept;
        [[nodiscard]] pandape::core::PartitionToolPaths partitionTools() const;
        [[nodiscard]] pandape::core::IsoBuilderSettings isoBuilderSettings() const;
        [[nodiscard]] pandape::core::LocalModeSettings localModeSettings() const;
        [[nodiscard]] pandape::core::VirtualizationSettings virtualizationSettings() const;

    private:
        std::wstring m_binDirectory;
        std::wstring m_settingsPath;
        UserPreferences m_preferences;
    };
}
