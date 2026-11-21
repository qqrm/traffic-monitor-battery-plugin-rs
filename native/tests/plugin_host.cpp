// Independent MSVC consumer of the public TrafficMonitor C++ ABI and bounded Rust C ABI.
// This executable never links the plugin's implementation or starts the standalone app.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <PluginInterface.h>
#include "battery_ffi.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <chrono>
#include <climits>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <cwchar>
#include <filesystem>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <iterator>
#include <limits>
#include <set>
#include <sstream>
#include <stdexcept>
#include <string>
#include <thread>
#include <type_traits>
#include <vector>

namespace {
using Clock = std::chrono::steady_clock;
std::vector<std::string> checks;
std::uint64_t concurrent_reads{};
unsigned concurrent_publications{};
unsigned readers_observing_publication{};

void require(bool passed, const char* description) {
    if (!passed) throw std::runtime_error(description);
    checks.emplace_back(description);
}

template <typename Function>
Function symbol(HMODULE module, const char* name) {
    const auto address = GetProcAddress(module, name);
    if (address == nullptr) throw std::runtime_error(std::string("Missing export: ") + name);
    return std::bit_cast<Function>(address);
}

std::wstring checked_string(const wchar_t* text, std::size_t capacity = 8192) {
    if (text == nullptr) throw std::runtime_error("A host string getter returned null");
    const auto length = wcsnlen_s(text, capacity);
    if (length == capacity) throw std::runtime_error("A host string is not bounded/NUL terminated");
    return {text, length};
}

template <std::size_t Size>
std::wstring text(const std::uint16_t (&value)[Size]) {
    static_assert(sizeof(wchar_t) == sizeof(std::uint16_t));
    return checked_string(reinterpret_cast<const wchar_t*>(value), Size);
}

std::string utf8(const std::wstring& value) {
    if (value.empty()) return {};
    if (value.size() > static_cast<std::size_t>((std::numeric_limits<int>::max)()))
        throw std::runtime_error("Text too large");
    const auto length = static_cast<int>(value.size());
    const int needed = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, value.data(), length, nullptr, 0, nullptr, nullptr);
    if (needed == 0) throw std::runtime_error("Invalid UTF-16 returned by plugin");
    std::string result(static_cast<std::size_t>(needed), '\0');
    if (WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, value.data(), length, result.data(), needed, nullptr, nullptr) != needed)
        throw std::runtime_error("UTF-16 conversion failed");
    return result;
}

std::string json(const std::string& value) {
    std::ostringstream output;
    output << '"';
    for (const unsigned char character : value) {
        switch (character) {
        case '"': output << "\\\""; break;
        case '\\': output << "\\\\"; break;
        case '\n': output << "\\n"; break;
        case '\r': output << "\\r"; break;
        case '\t': output << "\\t"; break;
        default:
            if (character < 0x20) output << "\\u" << std::hex << std::setw(4) << std::setfill('0') << static_cast<int>(character) << std::dec;
            else output << static_cast<char>(character);
        }
    }
    output << '"';
    return output.str();
}

std::string environment(const wchar_t* name) {
    wchar_t value[256]{};
    const auto length = GetEnvironmentVariableW(name, value, static_cast<DWORD>(std::size(value)));
    return length > 0 && length < std::size(value) ? utf8(value) : std::string{};
}

using SnapshotFn = std::int32_t (*)(WbSnapshot*, std::size_t);
using GetOptionsFn = std::int32_t (*)(WbOptions*, std::size_t);
using SetOptionsFn = std::int32_t (*)(const WbOptions*, std::size_t);
using SetDirFn = std::int32_t (*)(const std::uint16_t*, std::size_t);
static_assert(sizeof(WbSlot) == 488);
static_assert(sizeof(WbSnapshot) == 17040);
static_assert(sizeof(WbOptions) == 16);

WbSnapshot snapshot(SnapshotFn copy) {
    WbSnapshot result{};
    if (copy(&result, sizeof(result)) != 0) throw std::runtime_error("Snapshot copy failed");
    if (result.abi_version != 1 || result.slot_count != 16) throw std::runtime_error("Snapshot ABI mismatch");
    return result;
}

template <typename Value, typename Getter>
Value check_output_canaries(Getter getter) {
    struct Guarded {
        unsigned char before[32];
        Value value;
        unsigned char after[32];
    };
    static_assert(std::is_trivially_copyable_v<Value>);
    static_assert(offsetof(Guarded, value) == 32);
    static_assert(offsetof(Guarded, after) == 32 + sizeof(Value));
    Guarded guarded{};
    std::memset(&guarded, 0x5a, sizeof(guarded));
    std::array<unsigned char, sizeof(Guarded)> original{};
    std::memcpy(original.data(), &guarded, sizeof(guarded));
    for (const std::size_t size : {std::size_t{0}, std::size_t{1}, sizeof(Value) - 1,
                                   sizeof(Value) + 1, (std::numeric_limits<std::size_t>::max)()}) {
        require(getter(&guarded.value, size) != 0, "FFI rejects unsupported output sizes");
        require(std::memcmp(&guarded, original.data(), sizeof(guarded)) == 0,
                "rejected FFI output leaves every byte and both canaries unchanged");
    }
    require(getter(&guarded.value, sizeof(Value)) == 0, "exact-size FFI output succeeds");
    require(std::all_of(std::begin(guarded.before), std::end(guarded.before), [](unsigned char c) { return c == 0x5a; }) &&
            std::all_of(std::begin(guarded.after), std::end(guarded.after), [](unsigned char c) { return c == 0x5a; }),
            "successful FFI copy preserves both red zones");
    return guarded.value;
}

template <typename Predicate>
WbSnapshot wait_snapshot(SnapshotFn copy, Predicate condition, const char* description, int seconds = 30) {
    const auto deadline = Clock::now() + std::chrono::seconds(seconds);
    for (;;) {
        auto result = snapshot(copy);
        if (condition(result)) return result;
        if (Clock::now() >= deadline) throw std::runtime_error(std::string("Timed out: ") + description + "; " + utf8(text(result.error)));
        std::this_thread::sleep_for(std::chrono::milliseconds(25));
    }
}

bool preview_ready(const WbSnapshot& current) {
    if (!text(current.error).empty()) return false;
    std::set<int> measured;
    int assigned = 0;
    for (const auto& slot : current.slots) {
        if ((slot.flags & 32U) == 0) continue;
        if ((slot.flags & 16U) == 0) return false;
        ++assigned;
        measured.insert(slot.percent);
    }
    return assigned == 4 && measured == std::set<int>{-1, 12, 38, 72};
}

void concurrent_contract(ITMPlugin* plugin, SnapshotFn copy, bool publish_preview) {
    constexpr std::size_t reader_count = 4;
    std::atomic<bool> failed{false};
    std::atomic<bool> start{false};
    std::atomic<unsigned> ready{};
    std::array<std::atomic<std::uint64_t>, reader_count> reads{};
    std::array<std::atomic<std::uint64_t>, reader_count> first_revision{};
    std::array<std::atomic<std::uint64_t>, reader_count> last_revision{};
    std::vector<std::jthread> readers;
    for (std::size_t index = 0; index < reader_count; ++index) {
        readers.emplace_back([&, index](std::stop_token stop) {
            try {
                first_revision[index] = snapshot(copy).revision;
                ready.fetch_add(1);
                while (!start.load() && !stop.stop_requested()) std::this_thread::yield();
                while (!stop.stop_requested()) {
                    const auto current = snapshot(copy);
                    if (publish_preview && !preview_ready(current)) failed = true;
                    last_revision[index] = current.revision;
                    for (int i = 0; i < 16; ++i) {
                        auto* item = plugin->GetItem(i);
                        if (item == nullptr) throw std::runtime_error("concurrent item disappeared");
                        if (checked_string(item->GetItemId()).empty()) failed = true;
                        (void)utf8(checked_string(item->GetItemValueText()));
                        (void)utf8(checked_string(item->GetItemLableText()));
                    }
                    (void)utf8(checked_string(plugin->GetTooltipInfo()));
                    reads[index].fetch_add(1);
                    std::this_thread::yield();
                }
            } catch (...) { failed = true; }
        });
    }
    std::exception_ptr writer_failure;
    try {
        const auto deadline = Clock::now() + std::chrono::seconds(10);
        while (ready.load() != reader_count && !failed.load() && Clock::now() < deadline)
            std::this_thread::sleep_for(std::chrono::milliseconds(1));
        if (ready.load() != reader_count || failed.load()) throw std::runtime_error("concurrent readers did not start");
        start = true;
        if (publish_preview) {
            for (int round = 0; round < 8; ++round) {
                const auto before = snapshot(copy).revision;
                for (int tick = 0; tick < 25; ++tick) plugin->DataRequired();
                plugin->OnPluginCommand(0, nullptr, nullptr);
                (void)wait_snapshot(copy, [before](const WbSnapshot& current) {
                    return current.revision > before && preview_ready(current);
                }, "a forced preview refresh publishes while readers are active");
                ++concurrent_publications;
            }
        } else {
            // Do not multiply real hardware scans just to stress getters.
            for (int tick = 0; tick < 200; ++tick) plugin->DataRequired();
        }
        for (;;) {
            bool observed = true;
            for (std::size_t index = 0; index < reader_count; ++index)
                observed &= reads[index].load() > 0 && (!publish_preview || last_revision[index].load() > first_revision[index].load());
            if (observed) break;
            if (failed.load() || Clock::now() >= deadline) throw std::runtime_error("readers did not observe the required published snapshots");
            std::this_thread::sleep_for(std::chrono::milliseconds(1));
        }
    } catch (...) { writer_failure = std::current_exception(); }
    for (auto& reader : readers) reader.request_stop();
    for (auto& reader : readers) reader.join();
    if (writer_failure) std::rethrow_exception(writer_failure);
    for (std::size_t index = 0; index < reader_count; ++index) {
        concurrent_reads += reads[index].load();
        if (last_revision[index].load() > first_revision[index].load()) ++readers_observing_publication;
    }
    require(!failed.load(), "concurrent host callbacks return complete bounded UTF-16 snapshots");
    require(concurrent_reads >= reader_count, "every concurrent reader completed its getter sequence");
    if (publish_preview)
        require(concurrent_publications == 8 && readers_observing_publication == reader_count,
                "all four readers observed new snapshots during eight verified publications");
}

std::string file_text(const std::filesystem::path& path) {
    std::ifstream stream(path, std::ios::binary);
    if (!stream) throw std::runtime_error("Cannot read configuration evidence");
    return {std::istreambuf_iterator<char>(stream), std::istreambuf_iterator<char>()};
}

void write_report(const std::filesystem::path& path, const std::string& mode, const std::string& failure,
                  const WbSnapshot& current, double callback_ms) {
    std::ofstream output(path, std::ios::binary | std::ios::trunc);
    if (!output) throw std::runtime_error("Cannot write harness report");
    output << "{\"schema\":1,\"source_sha\":" << json(environment(L"GITHUB_SHA"))
           << ",\"run_id\":" << json(environment(L"GITHUB_RUN_ID"))
           << ",\"mode\":" << json(mode) << ",\"physical_hardware_tested\":false,\"callback_ms\":" << callback_ms
           << ",\"concurrent_reads\":" << concurrent_reads << ",\"concurrent_publications\":" << concurrent_publications
           << ",\"readers_observing_publication\":" << readers_observing_publication
           << ",\"checks\":[";
    for (std::size_t i = 0; i < checks.size(); ++i) output << (i == 0 ? "" : ",") << json(checks[i]);
    output << "],\"failure\":" << (failure.empty() ? "null" : json(failure)) << ",\"slots\":[";
    for (std::size_t i = 0; i < std::size(current.slots); ++i) {
        const auto& slot = current.slots[i];
        output << (i == 0 ? "" : ",") << "{\"index\":" << i << ",\"name\":" << json(utf8(text(slot.name)))
               << ",\"label\":" << json(utf8(text(slot.label))) << ",\"value\":" << json(utf8(text(slot.value)))
               << ",\"percent\":" << slot.percent << ",\"flags\":" << slot.flags << '}';
    }
    output << "],\"revision\":" << current.revision << ",\"tooltip\":" << json(utf8(text(current.tooltip)))
           << ",\"error\":" << json(utf8(text(current.error))) << "}\n";
}

void exercise(ITMPlugin* plugin, SnapshotFn copy, GetOptionsFn get_options, SetOptionsFn set_options,
              const std::wstring& mode, WbSnapshot& result, double& callback_ms) {
    require(plugin->GetAPIVersion() == 7, "TrafficMonitor V1.86 API version 7");
    require(checked_string(plugin->GetInfo(ITMPlugin::TMI_NAME)) == L"Wireless Battery", "plugin identity returned through C++ vtable");
    for (int index = 0; index < ITMPlugin::TMI_MAX; ++index)
        require(!checked_string(plugin->GetInfo(static_cast<ITMPlugin::PluginInfoIndex>(index))).empty(), "all host metadata is nonempty UTF-16");
    std::set<std::wstring> ids;
    for (int index = 0; index < 16; ++index) {
        auto* item = plugin->GetItem(index);
        require(item != nullptr, "display slot enumerates through official C++ interface");
        std::wostringstream expected;
        expected << L"qqrm.battery." << std::setw(2) << std::setfill(L'0') << index + 1;
        require(checked_string(item->GetItemId()) == expected.str(), "display slot has stable namespaced ID");
        ids.insert(checked_string(item->GetItemId()));
        require(!checked_string(item->GetItemName()).empty(), "display slot has a readable name");
        require(!item->IsCustomDraw(), "TrafficMonitor owns item drawing and layout");
        require(checked_string(item->GetItemValueSampleText()).find(L"100%") != std::wstring::npos, "host width sample reserves a full battery percentage");
    }
    require(ids.size() == 16 && plugin->GetItem(-1) == nullptr && plugin->GetItem(16) == nullptr && plugin->GetItem(INT_MAX) == nullptr,
            "slot enumeration is finite and bounds checked");
    require(plugin->GetCommandCount() >= 3, "refresh settings and preview commands are exposed");
    require(!checked_string(plugin->GetCommandName(0)).empty(), "refresh command has a host menu label");
    require(copy(nullptr, sizeof(WbSnapshot)) != 0, "FFI rejects a null snapshot output");
    const auto guarded_snapshot = check_output_canaries<WbSnapshot>(copy);
    require(guarded_snapshot.abi_version == 1 && guarded_snapshot.slot_count == 16,
            "canary-protected snapshot carries the supported ABI");
    (void)check_output_canaries<WbOptions>(get_options);
    WbSnapshot sentinel;
    std::memset(&sentinel, 0x5a, sizeof(sentinel));
    const auto before = sentinel;
    require(copy(&sentinel, sizeof(sentinel) - 1) != 0 && std::memcmp(&sentinel, &before, sizeof(sentinel)) == 0,
            "FFI rejects short output buffers without modifying them");
    WbOptions options{};
    require(get_options(&options, sizeof(options)) == 0, "bounded options getter succeeds");
    require(options.abi_version == 1 && options.poll_interval_secs == 60 && options.preview == (mode == L"preview" ? 1U : 0U),
            "TrafficMonitor configuration directory and persisted options are respected");
    const std::array<WbOptions, 6> invalid_options{{
        {options.abi_version, 0, options.preview, 0},
        {options.abi_version, 3601, options.preview, 0},
        {0, options.poll_interval_secs, options.preview, 0},
        {options.abi_version + 1, options.poll_interval_secs, options.preview, 0},
        {options.abi_version, options.poll_interval_secs, 2, 0},
        {options.abi_version, options.poll_interval_secs, options.preview, 1},
    }};
    for (const auto& invalid : invalid_options) {
        require(set_options(&invalid, sizeof(invalid)) != 0, "invalid options version flags or poll interval are rejected");
        WbOptions retained{};
        require(get_options(&retained, sizeof(retained)) == 0 && std::memcmp(&options, &retained, sizeof(options)) == 0,
                "rejected options do not overwrite valid settings");
    }

    const auto initial = snapshot(copy);
    const auto begin = Clock::now();
    plugin->DataRequired();
    callback_ms = std::chrono::duration<double, std::milli>(Clock::now() - begin).count();
    require(callback_ms < 250.0, "host polling callback queues work without blocking on hardware");
    if (mode == L"preview") {
        result = wait_snapshot(copy, preview_ready, "four explicit preview readings");
        require(text(result.error).empty(), "preview poll has no runtime error");
        require(text(result.tooltip).find(L"DEMO") != std::wstring::npos, "preview tooltip cannot be mistaken for physical measurements");
        bool charging = false;
        bool unknown = false;
        for (int index = 0; index < 16; ++index) {
            const auto& slot = result.slots[index];
            if ((slot.flags & 32U) == 0) continue;
            auto* item = plugin->GetItem(index);
            const auto value = checked_string(item->GetItemValueText());
            require((checked_string(item->GetItemLableText()) + value).find(L"Demo") != std::wstring::npos, "every demo slot is labelled explicitly");
            if (slot.percent >= 0) {
                require(value.find(std::to_wstring(slot.percent) + L"%") != std::wstring::npos, "host value getter returns measured percentage");
                require(std::abs(item->GetResourceUsageGraphValue() - static_cast<float>(slot.percent) / 100.0F) < 0.0001F,
                        "host resource graph uses bounded battery level");
            } else {
                unknown = value.find(L"0%") == std::wstring::npos;
            }
            charging |= slot.percent == 38 && (slot.flags & 2U) != 0;
        }
        require(charging, "charging state is preserved by the plugin");
        require(unknown, "unknown battery is not fabricated as zero percent");

        const auto revision = result.revision;
        plugin->OnPluginCommand(0, nullptr, nullptr);
        const auto refreshed = wait_snapshot(copy, [revision](const WbSnapshot& s) { return s.revision > revision && preview_ready(s); }, "menu refresh completes");
        bool same_slots = true;
        for (int i = 0; i < 16; ++i) same_slots &= text(result.slots[i].name) == text(refreshed.slots[i].name);
        require(same_slots, "explicit refresh preserves device to slot assignments");
        result = refreshed;
    } else {
        plugin->OnPluginCommand(0, nullptr, nullptr);
        result = wait_snapshot(copy, [initial](const WbSnapshot& s) { return s.revision > initial.revision; }, "real Windows backend completes", 60);
        bool honest = text(result.tooltip).find(L"DEMO") == std::wstring::npos;
        for (const auto& slot : result.slots) honest &= (slot.flags & 16U) == 0;
        require(honest, "default real mode never substitutes demo devices");
        require(text(result.error).empty(), "real Windows enumeration completes without a runtime error");
    }

    concurrent_contract(plugin, copy, mode == L"preview");
}
} // namespace

int wmain(int argc, wchar_t** argv) {
    if (argc != 5) {
        std::cerr << "usage: plugin_host.exe DLL CONFIG_DIRECTORY preview|real|invalid REPORT.json\n";
        return 2;
    }
    const std::filesystem::path dll = std::filesystem::absolute(argv[1]);
    const std::filesystem::path config = std::filesystem::absolute(argv[2]);
    const std::wstring mode = argv[3];
    const std::filesystem::path output = argv[4];
    WbSnapshot result{};
    double callback_ms = 0;
    std::string failure;
    try {
        require(mode == L"preview" || mode == L"real" || mode == L"invalid", "harness mode is explicit");
        HMODULE module = LoadLibraryExW(dll.c_str(), nullptr, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
        require(module != nullptr, "packaged DLL loads through the Windows loader");
        using Entry = ITMPlugin* (*)();
        const auto entry = symbol<Entry>(module, "TMPluginGetInstance");
        auto* plugin = entry();
        require(plugin != nullptr && plugin == entry(), "entry returns one stable plugin instance");
        const auto copy = symbol<SnapshotFn>(module, "wb_copy_snapshot");
        const auto get_options = symbol<GetOptionsFn>(module, "wb_get_options");
        const auto set_options = symbol<SetOptionsFn>(module, "wb_set_options");
        const auto set_dir = symbol<SetDirFn>(module, "wb_set_config_dir");
        require(set_dir(nullptr, 1) != 0, "FFI rejects null nonempty configuration paths");
        const auto path = config.wstring();
        if (mode == L"invalid") {
            const auto original = file_text(config / L"traffic-monitor-battery.json");
            require(set_dir(reinterpret_cast<const std::uint16_t*>(path.c_str()), path.size()) != 0, "malformed settings are reported as an error");
            result = snapshot(copy);
            require(!text(result.error).empty(), "configuration failure is visible to the host");
            require(file_text(config / L"traffic-monitor-battery.json") == original, "malformed settings are never silently overwritten");
        } else {
            plugin->OnExtenedInfo(ITMPlugin::EI_CONFIG_DIR, path.c_str());
            exercise(plugin, copy, get_options, set_options, mode, result, callback_ms);
            require(FreeLibrary(module) != 0, "host shutdown can release its DLL reference");
            require(GetModuleHandleW(dll.filename().c_str()) != nullptr, "active worker pins the DLL against execution after unload");
            require(plugin == entry(), "pinned plugin stays callable after host reference release");
        }
    } catch (const std::exception& error) {
        failure = error.what();
    }
    try { write_report(output, utf8(mode), failure, result, callback_ms); }
    catch (const std::exception& error) { std::cerr << error.what() << '\n'; return 1; }
    if (!failure.empty()) { std::cerr << failure << '\n'; return 1; }
    std::cout << checks.size() << " native plugin checks passed\n";
    return 0;
}
