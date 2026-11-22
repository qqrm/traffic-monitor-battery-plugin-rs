// SPDX-License-Identifier: GPL-3.0-or-later
// Fixed-layout, copy-only Rust/MSVC boundary. No allocator or C++ object crosses it.
#pragma once
#include <cstddef>
#include <cstdint>
#include <type_traits>

inline constexpr std::uint32_t WB_ABI_VERSION = 3;
inline constexpr std::size_t WB_SLOT_COUNT = 16;
inline constexpr std::uint32_t WB_CONNECTED = 1;
inline constexpr std::uint32_t WB_CHARGING = 2;
inline constexpr std::uint32_t WB_ASLEEP = 4;
inline constexpr std::uint32_t WB_STALE = 8;
inline constexpr std::uint32_t WB_PREVIEW = 16;
inline constexpr std::uint32_t WB_ASSIGNED = 32;
inline constexpr std::uint32_t WB_HIDDEN = 64;
inline constexpr std::uint32_t WB_SHOW_PERCENT = 128;

struct WbSlot {
    std::uint16_t key[256];  // stable device identity for per-device show/hide
    std::uint16_t name[128];
    std::uint16_t label[64];
    std::uint16_t value[48];
    std::int32_t percent;
    std::uint32_t flags;
    // DeviceKind: 0 unknown, 1 mouse, 2 headset, 3 keyboard, 4 gamepad, 5 phone.
    std::uint32_t kind;
};

struct WbSnapshot {
    std::uint32_t abi_version;
    std::uint32_t slot_count;
    std::uint64_t revision;
    WbSlot slots[WB_SLOT_COUNT];
    std::uint16_t tooltip[4096];
    std::uint16_t error[512];
};

struct WbOptions {
    std::uint32_t abi_version;
    std::uint32_t poll_interval_secs;
    std::uint32_t preview;
    std::uint32_t show_percent;
};

static_assert(sizeof(wchar_t) == sizeof(std::uint16_t));
static_assert(std::is_standard_layout_v<WbSnapshot>);
static_assert(sizeof(WbSlot) == 1004);   // 256+128+64+48 UTF-16 units + i32 + u32 + u32 kind
static_assert(offsetof(WbSnapshot, slots) == 16);
static_assert(sizeof(WbSnapshot) == 25296);
static_assert(sizeof(WbOptions) == 16);

// UTF-16 arrays are always NUL terminated after a successful copy. All functions
// return 0 on success; errors are explicit and never unwind into the host.
extern "C" {
std::int32_t wb_copy_snapshot(WbSnapshot* out, std::size_t size) noexcept;
std::int32_t wb_tick() noexcept;
std::int32_t wb_refresh() noexcept;
std::int32_t wb_set_config_dir(const std::uint16_t* path, std::size_t length) noexcept;
std::int32_t wb_get_options(WbOptions* out, std::size_t size) noexcept;
std::int32_t wb_set_options(const WbOptions* options, std::size_t size) noexcept;
std::int32_t wb_reset_bindings() noexcept;
std::int32_t wb_set_device_visible(const std::uint16_t* key, std::size_t key_len, std::uint8_t visible) noexcept;
void* wb_plugin_instance() noexcept;
}
