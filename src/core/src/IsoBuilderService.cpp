#include "pandape/core/IsoBuilderService.hpp"

#include <stdexcept>
#include <utility>
#include <vector>

namespace
{
    void requireSuccess(const pandape::core::CliToolResult& result, const char* operation)
    {
        if (!result.succeeded())
        {
            throw std::runtime_error(std::string{"oscdimg failed while "} + operation +
                " (exit=" + std::to_string(result.exitCode) + ")");
        }
    }
}

namespace pandape::core
{
    IsoBuilderService::IsoBuilderService(CliToolRunner& runner, IsoBuilderSettings settings)
        : m_runner(runner), m_settings(std::move(settings))
    {
    }

    void IsoBuilderService::CreateIso(const std::wstring& sourceDir, const std::wstring& outputIso) const
    {
        if (m_settings.oscdimgExecutable.empty() || m_settings.etfsbootPath.empty() ||
            m_settings.efisysPath.empty() || sourceDir.empty() || outputIso.empty())
        {
            throw std::invalid_argument("ISO builder paths and source/output locations are required.");
        }

        // Keep the complete boot-data expression as one argv item. oscdimg
        // receives the inner quotes required for paths that contain spaces.
        const std::wstring bootData = L"-bootdata:2#p0,e,b\"" + m_settings.etfsbootPath +
            L"\"#pEF,e,b\"" + m_settings.efisysPath + L"\"";
        requireSuccess(
            m_runner.run(
                m_settings.oscdimgExecutable,
                {L"-m", L"-n", L"-o", L"-l" + m_settings.volumeLabel, bootData, sourceDir, outputIso}),
            "creating the dual-boot ISO");
    }
}
