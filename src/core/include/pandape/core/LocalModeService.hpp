#pragma once

#include "pandape/core/CliToolRunner.hpp"

#include <string>

namespace pandape::core
{
    struct LocalModeSettings
    {
        std::wstring bcdeditExecutable{L"bcdedit.exe"};
        std::wstring installDirectory{L"C:\\PanDaPE"};
        std::wstring sourceWim;
        std::wstring sourceSdi;
        std::wstring sourceNt5Loader;
        std::wstring nt5LoaderTarget{L"C:\\FENPE"};
        std::wstring entryDescription{L"PanDaPE Local Mode"};
    };

    class LocalModeService final
    {
    public:
        LocalModeService(CliToolRunner& runner, LocalModeSettings settings);

        void InstallToLocal();
        void UninstallFromLocal();

    private:
        CliToolRunner& m_runner;
        LocalModeSettings m_settings;
    };
}
