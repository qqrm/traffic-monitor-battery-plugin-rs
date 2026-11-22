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
#include <memory>
#include <new>
#include "battery_ffi.h"
#include "resource.h"
// Reuse the proven drawing primitives from NativeDeviceBattery / better-TMAI-usage:
// DibSurface + premultiplied AlphaBlend, translucent charge bar and brand mark.
#include "PluginDraw.h"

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
    for (std::size_t index = 0; index < WB_SLOT_COUNT; ++index) {
        const auto& slot = data.slots[index];
        const auto row = static_cast<int>(index);
        set_cell(list, row, 1, (slot.flags & WB_ASSIGNED) != 0
            ? wide(slot.name) : tr(L"No device assigned", L"Устройство не назначено"));
        set_cell(list, row, 2, wide(slot.value));
        const wchar_t* status{};
        if ((slot.flags & WB_ASSIGNED) == 0) {
            status = tr(L"Waiting", L"Ожидание");
        } else if ((slot.flags & WB_STALE) != 0 || (slot.flags & WB_CONNECTED) == 0) {
            status = tr(L"Offline", L"Не подключено");
        } else if ((slot.flags & WB_ASLEEP) != 0) {
            status = tr(L"Sleeping", L"Спит");
        } else if ((slot.flags & WB_CHARGING) != 0) {
            status = tr(L"Charging", L"Заряжается");
        } else {
            status = slot.percent >= 0 ? tr(L"Connected", L"Подключено")
                                     : tr(L"Unknown level", L"Заряд неизвестен");
        }
        set_cell(list, row, 3, status);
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
    ListView_SetExtendedListViewStyle(list, LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER);
    const std::array<const wchar_t*, 4> titles{
        tr(L"Item", L"Элемент"), tr(L"Device", L"Устройство"),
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
    for (std::size_t index = 0; index < WB_SLOT_COUNT; ++index) {
        wchar_t text[16]{};
        swprintf_s(text, L"BAT%zu", index + 1);
        LVITEMW item{};
        item.mask = LVIF_TEXT;
        item.iItem = static_cast<int>(index);
        item.pszText = text;
        SendMessageW(list, LVM_INSERTITEMW, 0, reinterpret_cast<LPARAM>(&item));
    }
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
        SetDlgItemTextW(dialog, IDC_PREVIEW,
            tr(L"&Preview with example devices (demo)", L"&Показать пример устройств (демо)"));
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
        CheckDlgButton(dialog, IDC_PREVIEW, state->original.preview ? BST_CHECKED : BST_UNCHECKED);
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
            WbOptions options{WB_ABI_VERSION, interval,
                IsDlgButtonChecked(dialog, IDC_PREVIEW) == BST_CHECKED ? 1U : 0U, 0};
            const bool changed = options.poll_interval_secs != state->original.poll_interval_secs
                || options.preview != state->original.preview;
            if (changed && wb_set_options(&options, sizeof(options)) != 0) {
                ffi_error(dialog);
                return TRUE;
            }
            EndDialog(dialog, changed || state->action_changed ? ITMPlugin::OR_OPTION_CHANGED
                                                            : ITMPlugin::OR_OPTION_UNCHANGED);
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

class BatteryItem final : public IPluginItem {
public:
    void initialize(std::size_t index) noexcept {
        index_ = index;
        swprintf_s(id_, L"qqrm.battery.%02zu", index + 1);
        swprintf_s(name_, L"Battery %zu", index + 1);
        swprintf_s(label_, L"BAT%zu: ", index + 1);
    }
    const wchar_t* GetItemName() const noexcept override { return name_; }
    const wchar_t* GetItemId() const noexcept override { return id_; }
    // TrafficMonitor caches labels. Keep them stable; users rename them in the host.
    const wchar_t* GetItemLableText() const noexcept override { return label_; }
    const wchar_t* GetItemValueText() const noexcept override { return wide(snapshot().slots[index_].value); }
    const wchar_t* GetItemValueSampleText() const noexcept override { return L"100%"; }
    // Custom draw replicates the proven NativeDeviceBattery / AI-usage visual:
    // brand mark on the left, translucent vertical charge bar filled from the
    // bottom, and the percentage drawn on top. No standalone overlay.
    bool IsCustomDraw() const noexcept override { return true; }
    int GetItemWidth() const noexcept override { return 160; }
    int GetItemWidthEx(void* hDC) const noexcept override {
        if (hDC == nullptr) return GetItemWidth();
        return 160;
    }
    void DrawItem(void* hDC, int x, int y, int w, int h, bool dark_mode) noexcept override {
        HDC hdc = static_cast<HDC>(hDC);
        if (hdc == nullptr || w <= 0 || h <= 0) return;

        const auto& slot = snapshot().slots[index_];
        int percent = slot.percent;
        if (percent < 0) percent = 0;
        if (percent > 100) percent = 100;
        const bool charging = (slot.flags & WB_CHARGING) != 0;
        const COLORREF text_color = dark_mode ? RGB(255, 255, 255) : RGB(0, 0, 0);
        // Charging state uses the brand-green fill; low charge turns crimson,
        // mirroring the low-battery convention in the AI-usage plugin.
        const COLORREF fill_color = charging ? RGB(60, 190, 110)
            : (percent <= 15 ? RGB(220, 70, 70) : RGB(205, 205, 205));

        const int logo_size = h - 2;
        const RECT logo_rect{x, y, x + logo_size, y + logo_size};
        DrawLogitechMark(hdc, logo_rect, fill_color);

        const int bar_x = x + logo_size + 4;
        const int bar_w = w - logo_size - 4;
        const int bar_h = h - 2;
        const int bar_y = y + 1;
        const int fill_h = (bar_h * percent) / 100;
        if (fill_h > 0 && bar_w > 0) {
            const RECT fill_rect{bar_x, bar_y + bar_h - fill_h, bar_x + bar_w, bar_y + bar_h};
            DrawTranslucentRect(hdc, fill_rect, fill_color, 72);
        }

        wchar_t text[64]{};
        if (charging) {
            swprintf_s(text, L"%d%% +", percent);
        } else {
            swprintf_s(text, L"%d%%", percent);
        }
        const int old_bk = SetBkMode(hdc, TRANSPARENT);
        const COLORREF old_color = SetTextColor(hdc, text_color);
        RECT text_rect{bar_x, y, bar_x + bar_w, y + h};
        DrawTextW(hdc, text, -1, &text_rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SetTextColor(hdc, old_color);
        SetBkMode(hdc, old_bk);
    }
    int OnMouseEvent(MouseEventType type, int, int, void* hwnd, int) noexcept override {
        if (type != MT_DBCLICKED) {
            return 0;
        }
        show_options(hwnd);
        return 1;
    }
private:
    std::size_t index_{};
    wchar_t id_[32]{};
    wchar_t name_[32]{};
    wchar_t label_[32]{};
};

class BatteryPlugin final : public ITMPlugin {
public:
    BatteryPlugin() noexcept {
        for (std::size_t index = 0; index < items_.size(); ++index) {
            items_[index].initialize(index);
        }
    }
    IPluginItem* GetItem(int index) noexcept override {
        return index >= 0 && static_cast<std::size_t>(index) < items_.size()
            ? &items_[static_cast<std::size_t>(index)] : nullptr;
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
        if (index != EI_CONFIG_DIR || data == nullptr) {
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
    }
    int GetCommandCount() noexcept override { return 3; }
    const wchar_t* GetCommandName(int index) noexcept override {
        switch (index) {
        case 0: return tr(L"Refresh batteries", L"Обновить заряд батарей");
        case 1: return tr(L"Battery settings...", L"Настройки батарей...");
        case 2: return tr(L"Preview example devices (demo)", L"Показать пример устройств (демо)");
        default: return nullptr;
        }
    }
    void OnPluginCommand(int index, void* parent, void*) noexcept override {
        switch (index) {
        case 0: wb_refresh(); break;
        case 1: show_options(parent); break;
        case 2: {
            WbOptions options{};
            if (wb_get_options(&options, sizeof(options)) == 0) {
                options.preview = options.preview == 0 ? 1U : 0U;
                if (wb_set_options(&options, sizeof(options)) != 0) {
                    MessageBoxW(static_cast<HWND>(parent),
                        tr(L"Could not save preview settings.", L"Не удалось сохранить режим просмотра."),
                        kTitle, MB_OK | MB_ICONERROR);
                }
            }
            break;
        }
        default: break;
        }
    }
    int IsCommandChecked(int index) noexcept override {
        if (index != 2) { return 0; }
        WbOptions options{};
        return wb_get_options(&options, sizeof(options)) == 0 && options.preview != 0 ? 1 : 0;
    }
private:
    std::array<BatteryItem, WB_SLOT_COUNT> items_{};
};
}

extern "C" void* wb_plugin_instance() noexcept {
    // Initialized on the first TrafficMonitor entry-point call, never in DllMain.
    static BatteryPlugin plugin;
    return &plugin;
}
