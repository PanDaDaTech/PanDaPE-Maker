#pragma once

#include "pandape/core/CliToolRunner.hpp"

#include <string>

namespace pandape::core
{
    struct IsoBuilderSettings
    {
        std::wstring oscdimgExecutable;
        std::wstring etfsbootPath;
        std::wstring efisysPath;
        std::wstring volumeLabel{L"PanDaPE"};
    };

    class IsoBuilderService final
    {
    public:
        IsoBuilderService(CliToolRunner& runner, IsoBuilderSettings settings);

        void CreateIso(const std::wstring& sourceDir, const std::wstring& outputIso) const;

    private:
        CliToolRunner& m_runner;
        IsoBuilderSettings m_settings;
    };
}
