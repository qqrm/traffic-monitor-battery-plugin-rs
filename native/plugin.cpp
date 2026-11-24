// SPDX-License-Identifier: GPL-3.0-or-later
// TrafficMonitor owns every displayed taskbar pixel. This adapter supplies text
// through the official C++ ABI, plus an ordinary modal settings dialog on request.
#include <windows.h>
#include <commctrl.h>
#include <array>
#include <atomic>
#include <cstring>
#include <cwchar>
#include <iterator>
#include <limits>
#include <memory>
#include <new>
#include <string>
#include "battery_ffi.h"
#include "resource.h"
// Reuse the proven drawing primitives from NativeDeviceBattery / better-TMAI-usage:
// DibSurface + premultiplied AlphaBlend, translucent charge bar and brand mark.
#include "PluginDraw.h"
#include "DeviceMarkAssets.h"

// The unmodified MIT SDK has intentionally empty default virtual methods.
#pragma warning(push)
#pragma warning(disable: 4100)
#include "vendor/PluginInterface.h"
#pragma warning(pop)

#define WB_WIDEN_INNER(value) L##value
#define WB_WIDEN(value) WB_WIDEN_INNER(value)

namespace {
constexpr wchar_t kTitle[] = L"Wireless Battery - TrafficMonitor";
constexpr UINT_PTR kDialogTimer = 1;
std::atomic<unsigned short> language{0};
// TrafficMonitor sends its own value-text colour (white in the default dark
// theme). Icons use it so they look as crisp and bright as CPU/HDD text.
std::atomic<std::uint32_t> value_text_color{RGB(255, 255, 255)};
const int module_anchor = 0;

bool russian() noexcept {
    const auto id = language.load(std::memory_order_relaxed);
    return PRIMARYLANGID(id == 0 ? GetUserDefaultUILanguage() : id) == LANG_RUSSIAN;
}

const wchar_t* tr(const wchar_t* english, const wchar_t* ru) noexcept {
    return russian() ? ru : english;
}

HMODULE module_handle() noexcept {
    HMODULE module{};
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
                              GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                          reinterpret_cast<LPCWSTR>(&module_anchor), &module)) {
        return nullptr;
    }
    return module;
}

// Separate thread-local snapshots prevent readers from seeing a buffer being
// mutated by another thread. Returned text lives until this thread's next read.
const WbSnapshot& snapshot() noexcept {
    thread_local WbSnapshot result{};
    if (wb_copy_snapshot(&result, sizeof(result)) != 0 ||
        result.abi_version != WB_ABI_VERSION || result.slot_count != WB_SLOT_COUNT) {
        // Clear the POD buffer in place. Aggregate assignment materializes a
        // 17 KiB temporary on the host callback's stack (MSVC C6262).
        std::memset(&result, 0, sizeof(result));
        for (auto& slot : result.slots) {
            slot.percent = -1;
            slot.value[0] = 0x2014;
        }
        constexpr wchar_t error[] = L"Battery service is not ready.";
        static_assert(sizeof(error) <= sizeof(result.tooltip));
        std::memcpy(result.tooltip, error, sizeof(error));
    }
    return result;
}

const wchar_t* wide(const std::uint16_t* value) noexcept {
    return reinterpret_cast<const wchar_t*>(value);
}

// Pick a Lucide device-type alpha mask by DeviceKind (mouse/headset/keyboard/gamepad).
const std::uint8_t* device_mark(std::uint32_t kind) noexcept {
    switch (kind) {
    case 1: return MOUSE_MARK_ALPHA;
    case 2: return HEADPHONES_MARK_ALPHA;
    case 3: return KEYBOARD_MARK_ALPHA;
    case 4: return GAMEPAD_MARK_ALPHA;
    default: return MOUSE_MARK_ALPHA;
    }
}

void DrawDeviceMark(HDC hdc, const RECT& rect, const std::uint8_t* alpha, COLORREF color) noexcept {
    if (hdc == nullptr || rect.left >= rect.right || rect.top >= rect.bottom || alpha == nullptr) return;
    DibSurface surface(hdc, DEVICE_MARK_SIZE, DEVICE_MARK_SIZE);
    if (!surface.IsValid()) return;
    for (int i = 0; i < DEVICE_MARK_SIZE * DEVICE_MARK_SIZE; ++i) {
        surface.Pixels()[i] = PremultipliedPixel(color, alpha[i]);
    }
    BlendSurface(hdc, rect, surface);
}

struct DialogState {
    WbOptions original{WB_ABI_VERSION, 60, 0, 0};
    HFONT heading_font{};
    WbSnapshot shown{};
    bool had_runtime_error{};
    bool action_changed{};
};

void set_status(HWND dialog, const wchar_t* text) noexcept {
    SetDlgItemTextW(dialog, IDC_STATUS, text);
}

void ffi_error(HWND dialog) noexcept {
    const auto& data = snapshot();
    set_status(dialog, data.error[0] != 0 ? wide(data.error)
        : tr(L"Could not save settings. Check the configuration folder.",
             L"Не удалось сохранить настройки. Проверьте папку конфигурации."));
}

void set_cell(HWND list, int row, int column, const wchar_t* text) noexcept {
    LVITEMW item{};
    item.iSubItem = column;
    item.pszText = const_cast<wchar_t*>(text);
    SendMessageW(list, LVM_SETITEMTEXTW, static_cast<WPARAM>(row),
                 reinterpret_cast<LPARAM>(&item));
}

void update_readings(HWND dialog, DialogState& state) noexcept {
    const auto& data = snapshot();
    if (std::memcmp(&state.shown, &data, sizeof(data)) == 0) {
        return;
    }
    state.shown = data;
    HWND list = GetDlgItem(dialog, IDC_READINGS);
    SendMessageW(list, WM_SETREDRAW, FALSE, 0);
    // Rebuild the list from scratch. Show every assigned device (a stable key),
    // including sleeping/offline ones — the user can uncheck what they don't
    // need. Empty slots (no key) are never shown, so no BAT1..BAT16 placeholders.
    ListView_DeleteAllItems(list);
    int row = 0;
    for (const auto& slot : data.slots) {
        const bool assigned = (slot.flags & WB_ASSIGNED) != 0 && slot.key[0] != 0;
        if (!assigned) continue;
        LVITEMW item{};
        item.mask = LVIF_TEXT | LVIF_PARAM;
        item.iItem = row;
        item.iSubItem = 0;
        item.pszText = const_cast<wchar_t*>(wide(slot.name));
        // Store the slot index in LPARAM so Save can map the row back to a key.
        item.lParam = static_cast<LPARAM>(&slot - data.slots);
        const int inserted = ListView_InsertItem(list, &item);
        if (inserted < 0) continue;
        ListView_SetCheckState(list, inserted, (slot.flags & WB_HIDDEN) == 0 ? TRUE : FALSE);
        set_cell(list, inserted, 1, wide(slot.value));
        const wchar_t* status{};
        if ((slot.flags & WB_STALE) != 0 || (slot.flags & WB_CONNECTED) == 0) {
            status = tr(L"Offline", L"Не подключено");
        } else if ((slot.flags & WB_ASLEEP) != 0) {
            status = tr(L"Sleeping", L"Спит");
        } else if ((slot.flags & WB_CHARGING) != 0) {
            status = tr(L"Charging", L"Заряжается");
        } else {
            status = tr(L"Connected", L"Подключено");
        }
        set_cell(list, inserted, 2, status);
        ++row;
    }
    SendMessageW(list, WM_SETREDRAW, TRUE, 0);
    InvalidateRect(list, nullptr, TRUE);
    if (data.error[0] != 0) {
        set_status(dialog, wide(data.error));
        state.had_runtime_error = true;
    } else if (state.had_runtime_error) {
        set_status(dialog, L"");
        state.had_runtime_error = false;
    }
}

void initialize_list(HWND dialog) noexcept {
    HWND list = GetDlgItem(dialog, IDC_READINGS);
    ListView_SetExtendedListViewStyle(list,
        LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_CHECKBOXES);
    const std::array<const wchar_t*, 4> titles{
        tr(L"Show", L"Показывать"), tr(L"Device", L"Устройство"),
        tr(L"Battery", L"Заряд"), tr(L"Status", L"Состояние")};
    RECT bounds{};
    GetClientRect(list, &bounds);
    const int width = bounds.right - bounds.left - GetSystemMetrics(SM_CXVSCROLL) - 4;
    const std::array<int, 4> percentages{12, 44, 19, 25};
    for (int column = 0; column < 4; ++column) {
        LVCOLUMNW info{};
        info.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_FMT;
        info.pszText = const_cast<wchar_t*>(titles[static_cast<std::size_t>(column)]);
        info.cx = width * percentages[static_cast<std::size_t>(column)] / 100;
        info.fmt = LVCFMT_LEFT;
        SendMessageW(list, LVM_INSERTCOLUMNW, static_cast<WPARAM>(column),
                     reinterpret_cast<LPARAM>(&info));
    }
    // Rows are populated dynamically from the live snapshot by update_readings;
    // no placeholder BAT1..BAT16 rows for empty slots.
}

INT_PTR CALLBACK options_proc(HWND dialog, UINT message, WPARAM wparam, LPARAM lparam) noexcept {
    auto* state = reinterpret_cast<DialogState*>(GetWindowLongPtrW(dialog, DWLP_USER));
    switch (message) {
    case WM_INITDIALOG: {
        state = reinterpret_cast<DialogState*>(lparam);
        SetWindowLongPtrW(dialog, DWLP_USER, lparam);
        if (state == nullptr) {
            EndDialog(dialog, ITMPlugin::OR_OPTION_UNCHANGED);
            return TRUE;
        }
        SetDlgItemTextW(dialog, IDC_HEADING, tr(L"Wireless devices", L"Беспроводные устройства"));
        SetDlgItemTextW(dialog, IDC_REFRESH, tr(L"&Refresh now", L"&Обновить"));
        SetDlgItemTextW(dialog, IDC_RESET, tr(L"Reset device &slots...", L"&Сбросить привязки..."));
        SetDlgItemTextW(dialog, IDOK, tr(L"&Save", L"&Сохранить"));
        SetDlgItemTextW(dialog, IDCANCEL, tr(L"Cancel", L"Отмена"));
        const auto dpi = static_cast<int>(GetDpiForWindow(dialog));
        state->heading_font = CreateFontW(-MulDiv(14, dpi == 0 ? 96 : dpi, 72), 0, 0, 0,
            FW_SEMIBOLD, FALSE, FALSE, FALSE, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH, L"Segoe UI");
        if (state->heading_font != nullptr) {
            SendDlgItemMessageW(dialog, IDC_HEADING, WM_SETFONT,
                reinterpret_cast<WPARAM>(state->heading_font), TRUE);
        }
        if (wb_get_options(&state->original, sizeof(state->original)) != 0) {
            ffi_error(dialog);
        }
        SetDlgItemInt(dialog, IDC_INTERVAL, state->original.poll_interval_secs, FALSE);
        CheckDlgButton(dialog, IDC_SHOW_PERCENT,
            state->original.show_percent != 0 ? BST_CHECKED : BST_UNCHECKED);
        initialize_list(dialog);
        update_readings(dialog, *state);
        SetTimer(dialog, kDialogTimer, 500, nullptr);
        return TRUE;
    }
    case WM_TIMER:
        if (state != nullptr && wparam == kDialogTimer) {
            update_readings(dialog, *state);
        }
        return TRUE;
    case WM_COMMAND:
        if (state == nullptr) {
            return FALSE;
        }
        switch (LOWORD(wparam)) {
        case IDOK: {
            BOOL parsed{};
            const UINT interval = GetDlgItemInt(dialog, IDC_INTERVAL, &parsed, FALSE);
            if (!parsed || interval < 5 || interval > 3600) {
                set_status(dialog, tr(L"Enter an interval from 5 to 3600 seconds.",
                    L"Введите интервал от 5 до 3600 секунд."));
                SetFocus(GetDlgItem(dialog, IDC_INTERVAL));
                return TRUE;
            }
            WbOptions options{WB_ABI_VERSION, interval, state->original.preview,
                IsDlgButtonChecked(dialog, IDC_SHOW_PERCENT) == BST_CHECKED ? 1U : 0U};
            const bool changed = options.poll_interval_secs != state->original.poll_interval_secs
                || options.show_percent != state->original.show_percent;
            if (changed && wb_set_options(&options, sizeof(options)) != 0) {
                ffi_error(dialog);
                return TRUE;
            }
            // Persist per-device show/hide choices. Rows are dynamic; each row's
            // LPARAM is the slot index, and the key comes from the shown snapshot.
            HWND list = GetDlgItem(dialog, IDC_READINGS);
            const auto& data = state->shown;
            bool visibility_changed = false;
            const int count = ListView_GetItemCount(list);
            for (int row = 0; row < count; ++row) {
                LVITEMW read{};
                read.mask = LVIF_PARAM;
                read.iItem = row;
                if (!ListView_GetItem(list, &read)) continue;
                const std::size_t index = static_cast<std::size_t>(read.lParam);
                if (index >= WB_SLOT_COUNT) continue;
                const auto& slot = data.slots[index];
                if (slot.key[0] == 0) continue;
                const auto was_visible = (slot.flags & WB_HIDDEN) == 0;
                const auto is_visible = ListView_GetCheckState(list, row) != 0;
                if (was_visible == is_visible) continue;
                const std::size_t key_len = wcsnlen_s(wide(slot.key), 256);
                if (wb_set_device_visible(slot.key, key_len, is_visible ? 1 : 0) == 0) {
                    visibility_changed = true;
                }
            }
            EndDialog(dialog, changed || visibility_changed || state->action_changed
                ? ITMPlugin::OR_OPTION_CHANGED : ITMPlugin::OR_OPTION_UNCHANGED);
            return TRUE;
        }
        case IDCANCEL:
            EndDialog(dialog, state->action_changed ? ITMPlugin::OR_OPTION_CHANGED
                                                   : ITMPlugin::OR_OPTION_UNCHANGED);
            return TRUE;
        case IDC_REFRESH:
            if (wb_refresh() != 0) {
                ffi_error(dialog);
            } else {
                set_status(dialog, tr(L"Refresh requested.", L"Обновление запрошено."));
            }
            return TRUE;
        case IDC_RESET:
            if (MessageBoxW(dialog,
                tr(L"Reassign all Battery items to currently discovered devices? Your selected TrafficMonitor items will keep their numbers.",
                   L"Заново назначить обнаруженные устройства элементам Battery? Номера элементов TrafficMonitor сохранятся."),
                kTitle, MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES) {
                if (wb_reset_bindings() != 0) {
                    ffi_error(dialog);
                } else {
                    state->action_changed = true;
                    set_status(dialog, tr(L"Device slots reset. Refresh requested.", L"Привязки сброшены. Запрошено обновление."));
                }
            }
            return TRUE;
        default:
            return FALSE;
        }
    case WM_CLOSE:
        EndDialog(dialog, state != nullptr && state->action_changed ? ITMPlugin::OR_OPTION_CHANGED
                                                                  : ITMPlugin::OR_OPTION_UNCHANGED);
        return TRUE;
    case WM_DESTROY:
        KillTimer(dialog, kDialogTimer);
        if (state != nullptr && state->heading_font != nullptr) {
            DeleteObject(state->heading_font);
            state->heading_font = nullptr;
        }
        return TRUE;
    default:
        return FALSE;
    }
}

ITMPlugin::OptionReturn show_options(void* parent) noexcept {
    INITCOMMONCONTROLSEX controls{sizeof(controls), ICC_LISTVIEW_CLASSES | ICC_STANDARD_CLASSES};
    if (!InitCommonControlsEx(&controls)) {
        return ITMPlugin::OR_OPTION_UNCHANGED;
    }
    // The cached snapshot is 17 KiB. Keep it off the host UI thread's stack;
    // the modal call completes before this owner releases the dialog state.
    std::unique_ptr<DialogState> state{new (std::nothrow) DialogState};
    if (!state) {
        return ITMPlugin::OR_OPTION_UNCHANGED;
    }
    const auto result = DialogBoxParamW(module_handle(), MAKEINTRESOURCEW(IDD_OPTIONS),
        static_cast<HWND>(parent), options_proc, reinterpret_cast<LPARAM>(state.get()));
    if (result == -1) {
        MessageBoxW(static_cast<HWND>(parent), tr(L"Could not open the battery settings dialog.",
            L"Не удалось открыть настройки батарей."), kTitle, MB_OK | MB_ICONERROR);
    }
    return result == ITMPlugin::OR_OPTION_CHANGED ? ITMPlugin::OR_OPTION_CHANGED
                                                 : ITMPlugin::OR_OPTION_UNCHANGED;
}

// Only devices with a live reading get a taskbar tile. Saved bindings that are
// offline, stale or hidden by the user are still listed in Options so they can
// be managed, but they must never occupy a tile with a fake 0% charge.
bool is_live_slot(const WbSlot& slot) noexcept {
    return (slot.flags & WB_ASSIGNED) != 0 && (slot.flags & WB_CONNECTED) != 0
        && (slot.flags & WB_HIDDEN) == 0 && slot.key[0] != 0;
}

// One TrafficMonitor item draws a row of device tiles, mirroring the AI-usage
// plugin where a single item hosts several lanes. Each live device becomes one
// tile: brand mark on the left, translucent vertical charge bar filled from
// the bottom, and the percent drawn on top.
class BatteryItem final : public IPluginItem {
public:
    const wchar_t* GetItemName() const noexcept override { return L"Wireless Battery"; }
    const wchar_t* GetItemId() const noexcept override { return L"qqrm.battery"; }
    const wchar_t* GetItemLableText() const noexcept override { return L"Battery "; }
    const wchar_t* GetItemValueText() const noexcept override { return L""; }
    const wchar_t* GetItemValueSampleText() const noexcept override { return L"100% 100% 100%"; }
    bool IsCustomDraw() const noexcept override { return true; }
    // A single tile is ~52 px; let TrafficMonitor size the row to the number of
    // visible devices via GetItemWidthEx measured from the current snapshot.
    int GetItemWidth() const noexcept override { return 40; }
    int GetItemWidthEx(void* hDC) const noexcept override {
        (void)hDC;
        const auto& data = snapshot();
        std::size_t visible = 0;
        for (const auto& slot : data.slots) {
            if (is_live_slot(slot)) {
                ++visible;
            }
        }
        if (visible == 0) visible = 1;
        const std::size_t width = visible * 40;
        return width > static_cast<std::size_t>((std::numeric_limits<int>::max)())
            ? (std::numeric_limits<int>::max)() : static_cast<int>(width);
    }
    void DrawTile(HDC hdc, const WbSlot& slot, int x, int y, int w, int h,
        bool /*dark_mode*/, bool has_left_neighbor, bool has_right_neighbor) const noexcept {
        int percent = slot.percent;
        if (percent < 0) percent = 0;
        if (percent > 100) percent = 100;
        const bool charging = (slot.flags & WB_CHARGING) != 0;
        // Use TrafficMonitor's own text colour so icons are as bright and crisp
        // as the CPU/HDD labels; keep the charge colour only for the bar fill.
        const COLORREF text_color = static_cast<COLORREF>(
            value_text_color.load(std::memory_order_relaxed));
        const COLORREF fill_color = charging ? RGB(60, 190, 110)
            : (percent <= 15 ? RGB(220, 70, 70) : RGB(205, 205, 205));

        // Compact tile: device icon on the left, fixed short percent text,
        // optional charging icon on the right. Keep the whole item narrow.
        const int padding = 1;
        const int gap = 2;
        // Use almost the full item height for the icon so it stays legible in
        // the two-row taskbar layout (each row gets m_window_height / 2).
        const int icon_size = (std::max)(14, (std::min)(20, h - 2));
        const RECT tile_rect{x, y, x + w, y + h};

        // Translucent charge bar fills the tile from the very bottom pixel up,
        // matching the lower edge of TM's own items (e.g. HDD/CPU status bar).
        const int bar_h = h;
        const int bar_y = y;
        const int fill_h = (bar_h * percent) / 100;
        // Gap only on the side that has a neighbouring tile; the first and last
        // tiles keep their fill flush with the item's outer edge.
        const int inset_left = has_left_neighbor ? 1 : 0;
        const int inset_right = has_right_neighbor ? 1 : 0;
        if (fill_h > 0 && w > inset_left + inset_right) {
            const RECT fill_rect{x + inset_left, bar_y + bar_h - fill_h,
                x + w - inset_right, bar_y + bar_h};
            DrawTranslucentRect(hdc, fill_rect, fill_color, 72);
        }

        // Device-type icon always on the left. While charging, a small green
        // lightning bolt is drawn on top of it - no extra tile width needed.
        const int icon_top = tile_rect.top + (std::max)(0, (h - icon_size) / 2);
        const bool show_percent_flag = (slot.flags & WB_SHOW_PERCENT) != 0;
        const int icon_left = show_percent_flag ? x + padding : x + (w - icon_size) / 2;
        const RECT icon_rect{icon_left, icon_top, icon_left + icon_size, icon_top + icon_size};
        DrawDeviceMark(hdc, icon_rect, device_mark(slot.kind), text_color);
        // Charging is conveyed by the green fill colour, no extra glyph.

        // Percent text only when the user enabled it; otherwise the icon alone
        // is centered in the tile and the percentage is conveyed by the bar.
        if (show_percent_flag) {
            wchar_t text[32]{};
            swprintf_s(text, L"%d%%", percent);
            const int old_bk = SetBkMode(hdc, TRANSPARENT);
            const COLORREF old_color = SetTextColor(hdc, text_color);
            RECT text_rect{x + padding + icon_size + gap, y, x + w - padding, y + h};
            DrawTextW(hdc, text, -1, &text_rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            SetTextColor(hdc, old_color);
            SetBkMode(hdc, old_bk);
        }
    }
    void DrawItem(void* hDC, int x, int y, int w, int h, bool dark_mode) noexcept override {
        HDC hdc = static_cast<HDC>(hDC);
        if (hdc == nullptr || w <= 0 || h <= 0) return;
        const auto& data = snapshot();
        std::size_t visible = 0;
        for (const auto& slot : data.slots) {
            if (is_live_slot(slot)) ++visible;
        }
        if (visible == 0) visible = 1;
        const int tile_w = w / static_cast<int>(visible);
        int tile_index = 0;
        for (const auto& slot : data.slots) {
            if (!is_live_slot(slot)) continue;
            const bool has_left = tile_index > 0;
            const bool has_right = tile_index + 1 < static_cast<int>(visible);
            DrawTile(hdc, slot, x + tile_index * tile_w, y, tile_w, h,
                dark_mode, has_left, has_right);
            ++tile_index;
        }
    }
    int OnMouseEvent(MouseEventType type, int, int, void* hwnd, int) noexcept override {
        if (type != MT_DBCLICKED) return 0;
        show_options(hwnd);
        return 1;
    }
};

class BatteryPlugin final : public ITMPlugin {
public:
    IPluginItem* GetItem(int index) noexcept override {
        return index == 0 ? &item_ : nullptr;
    }
    void DataRequired() noexcept override { wb_tick(); }
    OptionReturn ShowOptionsDialog(void* parent) noexcept override { return show_options(parent); }
    const wchar_t* GetInfo(PluginInfoIndex index) noexcept override {
        switch (index) {
        case TMI_NAME: return L"Wireless Battery";
        case TMI_DESCRIPTION: return L"Wireless-device battery levels inside TrafficMonitor. Native Rust engine.";
        case TMI_AUTHOR: return L"qqrm";
        case TMI_COPYRIGHT: return L"GPL-3.0-or-later; qqrm and upstream contributors";
        case TMI_VERSION: return WB_WIDEN(WB_VERSION);
        case TMI_URL: return L"https://github.com/qqrm/traffic-monitor-battery-plugin-rs";
        default: return L"";
        }
    }
    const wchar_t* GetTooltipInfo() noexcept override { return wide(snapshot().tooltip); }
    void OnExtenedInfo(ExtendedInfoIndex index, const wchar_t* data) noexcept override {
        if (data == nullptr) {
            return;
        }
        if (index == EI_VALUE_TEXT_COLOR || index == EI_LABEL_TEXT_COLOR) {
            const auto parsed = std::wcstoul(data, nullptr, 10);
            if (parsed <= 0xFFFFFFU) {
                value_text_color.store(static_cast<std::uint32_t>(parsed),
                    std::memory_order_relaxed);
            }
            return;
        }
        if (index != EI_CONFIG_DIR) {
            return;
        }
        const auto length = wcsnlen_s(data, 32768);
        if (length != 0 && length < 32768) {
            wb_set_config_dir(reinterpret_cast<const std::uint16_t*>(data), length);
        }
    }
    void OnInitialize(ITrafficMonitor* host) noexcept override {
        if (host != nullptr && host->GetAPIVersion() >= 1) {
            language.store(host->GetLanguageId(), std::memory_order_relaxed);
        }
        // This TM fork never sends EI_CONFIG_DIR (its ExtendedInfoIndex enum
        // differs from the upstream SDK). Determine our own DLL folder and
        // configure the engine from it, so traffic-monitor-battery.json next to
        // the DLL is actually loaded. Never do this in DllMain.
        wchar_t path[MAX_PATH]{};
        const DWORD length = GetModuleFileNameW(module_handle(), path, MAX_PATH);
        if (length != 0 && length < MAX_PATH) {
            std::wstring directory(path, length);
            const auto slash = directory.find_last_of(L"\\/");
            if (slash != std::wstring::npos) {
                directory.resize(slash);
                wb_set_config_dir(reinterpret_cast<const std::uint16_t*>(directory.c_str()),
                    directory.size());
            }
        }
    }
private:
    BatteryItem item_{};
};
}

extern "C" void* wb_plugin_instance() noexcept {
    // Initialized on the first TrafficMonitor entry-point call, never in DllMain.
    static BatteryPlugin plugin;
    return &plugin;
}
