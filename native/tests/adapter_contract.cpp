// Compile the actual adapter translation unit. Only the Rust C ABI is replaced
// with deterministic fixtures; the native code under test is never rewritten.
// Production DLL/host integration remains the separate plugin_host.exe suite.
#define WB_VERSION "contract-test"
#include "../plugin.cpp"

#include <chrono>
#include <future>
#include <iostream>
#include <stdexcept>
#include <string>
#include <thread>

namespace {
thread_local WbSnapshot fixture{};
thread_local std::int32_t fixture_status{};

void require_contract(bool passed, const char* description) {
    if (!passed) throw std::runtime_error(description);
}

// Every observable getter reads the same thread-local snapshot: the tooltip is a
// borrowed pointer into it and the item width counts the live devices in it.
void set_fixture(const wchar_t* value, std::int32_t percent, std::uint32_t live_slots = 1) {
    std::memset(&fixture, 0, sizeof(fixture));
    fixture_status = 0;
    fixture.abi_version = WB_ABI_VERSION;
    fixture.slot_count = static_cast<std::uint32_t>(WB_SLOT_COUNT);
    const auto length = std::wcslen(value);
    require_contract(length < std::size(fixture.tooltip), "fixture fits the tooltip buffer");
    std::memcpy(fixture.tooltip, value, (length + 1) * sizeof(wchar_t));
    for (std::uint32_t index = 0; index < live_slots; ++index) {
        auto& slot = fixture.slots[index];
        slot.percent = percent;
        slot.flags = WB_ASSIGNED | WB_CONNECTED;
        slot.key[0] = static_cast<std::uint16_t>(L'K');
        slot.key[1] = static_cast<std::uint16_t>(index);
        std::memcpy(slot.value, value, (length + 1) * sizeof(wchar_t));
    }
}

void require_fallback(ITMPlugin* plugin, IPluginItem* item) {
    require_contract(std::wstring(plugin->GetTooltipInfo()).find(L"Battery service is not ready.") != std::wstring::npos,
                     "invalid ABI snapshot is not exposed to the host");
    require_contract(item->GetItemWidthEx(nullptr) == 40,
                     "invalid ABI snapshot cannot fabricate a measured tile");
}

void abi_contract() {
    auto* plugin = static_cast<ITMPlugin*>(wb_plugin_instance());
    auto* item = plugin->GetItem(0);
    if (item == nullptr) throw std::runtime_error("first adapter item exists");
    set_fixture(L"Fixture 72%", 72);
    require_contract(std::wstring(plugin->GetTooltipInfo()) == L"Fixture 72%", "valid fixture reaches the native getter");
    require_contract(item->GetItemWidthEx(nullptr) == 40, "one live device owns one tile");
    set_fixture(L"Fixture 72%", 72, 2);
    require_contract(item->GetItemWidthEx(nullptr) == 80, "each live device owns a tile");

    fixture_status = 1;
    require_fallback(plugin, item);
    for (const auto version : {0U, WB_ABI_VERSION + 1U}) {
        set_fixture(L"Invalid ABI", 72);
        fixture.abi_version = version;
        require_fallback(plugin, item);
    }
    for (const auto count : {0U, static_cast<std::uint32_t>(WB_SLOT_COUNT - 1), static_cast<std::uint32_t>(WB_SLOT_COUNT + 1)}) {
        set_fixture(L"Invalid count", 72);
        fixture.slot_count = count;
        require_fallback(plugin, item);
    }
    set_fixture(L"Recovered 13%", 13);
    require_contract(std::wstring(plugin->GetTooltipInfo()) == L"Recovered 13%", "valid snapshot recovers after rejection");
    std::cout << "CONTRACT_PASS: abi\n";
}

void pointer_lifetime_contract() {
    auto* plugin = static_cast<ITMPlugin*>(wb_plugin_instance());
    auto* item = plugin->GetItem(0);
    if (item == nullptr) throw std::runtime_error("first adapter item exists");
    std::promise<void> a_read;
    std::promise<void> b_read;
    auto a_ready = a_read.get_future();
    auto b_ready = b_read.get_future();
    std::exception_ptr a_error;
    std::exception_ptr b_error;
    std::thread first([&] {
        try {
            set_fixture(L"First thread 72%", 72);
            const wchar_t* retained = plugin->GetTooltipInfo();
            a_read.set_value();
            require_contract(b_ready.wait_for(std::chrono::seconds(3)) == std::future_status::ready,
                             "second thread reached the native getter");
            // No next getter on this thread: its borrowed pointer must remain
            // unchanged after another thread has completed its own getter.
            require_contract(std::wstring(retained) == L"First thread 72%",
                             "thread-local snapshot preserves a caller's borrowed pointer");
        } catch (...) { a_error = std::current_exception(); }
    });
    std::thread second([&] {
        try {
            require_contract(a_ready.wait_for(std::chrono::seconds(3)) == std::future_status::ready,
                             "first thread retained its native pointer");
            set_fixture(L"Second thread 13%", 13);
            const auto observed = std::wstring(plugin->GetTooltipInfo());
            b_read.set_value();
            require_contract(observed == L"Second thread 13%", "second thread reads its own snapshot");
        } catch (...) { b_error = std::current_exception(); }
    });
    first.join();
    second.join();
    if (a_error) std::rethrow_exception(a_error);
    if (b_error) std::rethrow_exception(b_error);
    std::cout << "CONTRACT_PASS: lifetime\n";
}
} // namespace

extern "C" std::int32_t wb_copy_snapshot(WbSnapshot* out, std::size_t size) noexcept {
    if (fixture_status != 0) return fixture_status;
    if (out == nullptr || size != sizeof(WbSnapshot)) return 1;
    std::memcpy(out, &fixture, sizeof(fixture));
    return 0;
}
extern "C" std::int32_t wb_tick() noexcept { return 0; }
extern "C" std::int32_t wb_refresh() noexcept { return 0; }
extern "C" std::int32_t wb_set_config_dir(const std::uint16_t*, std::size_t) noexcept { return 0; }
extern "C" std::int32_t wb_get_options(WbOptions*, std::size_t) noexcept { return 1; }
extern "C" std::int32_t wb_set_options(const WbOptions*, std::size_t) noexcept { return 1; }
extern "C" std::int32_t wb_reset_bindings() noexcept { return 0; }
extern "C" std::int32_t wb_set_device_visible(const std::uint16_t*, std::size_t, std::uint8_t) noexcept { return 0; }

int main(int argc, char** argv) {
    try {
        if (argc == 1) {
            abi_contract();
            pointer_lifetime_contract();
        } else if (argc == 2 && std::string(argv[1]) == "abi") {
            abi_contract();
        } else if (argc == 2 && std::string(argv[1]) == "lifetime") {
            pointer_lifetime_contract();
        } else {
            std::cerr << "usage: adapter_contract.exe [abi|lifetime]\n";
            return 2;
        }
        return 0;
    } catch (const std::exception& error) {
        std::cerr << "CONTRACT_FAIL: " << error.what() << '\n';
        return 10;
    }
}
