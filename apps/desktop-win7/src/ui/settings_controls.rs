use super::*;
use windows_sys::Win32::{Graphics::Gdi::CreateFontW, UI::Controls::EM_SETLIMITTEXT};

unsafe fn add_control(
    hwnd: HWND,
    state: &mut State,
    id: usize,
    class: &str,
    text: &str,
    style: u32,
    bounds: (i32, i32, i32, i32),
) -> bool {
    let (x, y, width, height) = bounds;
    let child = CreateWindowExW(
        0,
        wide(class).as_ptr(),
        wide(text).as_ptr(),
        WS_CHILD | WS_VISIBLE | style,
        x,
        y,
        width,
        height,
        hwnd,
        id as _,
        null_mut(),
        null_mut(),
    );
    if child.is_null() {
        return false;
    }
    SendMessageW(child, WM_SETFONT, state.font as usize, 1);
    state.controls.push((id, child));
    true
}

pub(super) unsafe fn create_controls(hwnd: HWND, state: &mut State) -> bool {
    state.font = CreateFontW(-16, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
    if state.font.is_null() {
        return false;
    }
    let specs = [
        (0, "STATIC", "欢迎使用 miniQ！请设置模型服务，模型名称也可手动输入。", 0, (24, 18, 566, 40)),
        (0, "STATIC", "API 地址", 0, (24, 76, 150, 24)),
        (BASE, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32, (184, 72, 392, 28)),
        (0, "STATIC", "模型", 0, (24, 124, 150, 24)),
        (MODEL, "COMBOBOX", "", WS_TABSTOP | CBS_DROPDOWN as u32 | CBS_AUTOHSCROLL as u32, (184, 120, 392, 240)),
        (0, "STATIC", "密钥（留空保留）", 0, (24, 172, 156, 24)),
        (KEY, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_PASSWORD as u32 | ES_AUTOHSCROLL as u32, (184, 168, 392, 28)),
        (0, "STATIC", "API 协议", 0, (24, 220, 150, 24)),
        (PROTOCOL, "COMBOBOX", "", WS_TABSTOP | CBS_DROPDOWNLIST as u32, (184, 216, 392, 160)),
        (CLEAR, "BUTTON", "保存时清除密钥（可取消）", WS_TABSTOP | BS_AUTOCHECKBOX as u32, (184, 260, 380, 28)),
        (LOAD_MODELS, "BUTTON", "查询模型", WS_TABSTOP, (184, 302, 110, 30)),
        (SAVE, "BUTTON", "保存", WS_TABSTOP, (310, 302, 110, 30)),
        (RETRY, "BUTTON", "重新读取设置", WS_TABSTOP, (436, 302, 140, 30)),
        (0, "STATIC", "保存到全局默认，并更新打开设置时的会话；不覆盖其他历史会话。\r\n密钥不回显；更换地址需新密钥或明确清除旧密钥。", 0, (24, 350, 552, 44)),
        (STATUS, "STATIC", "正在读取设置…", 0, (24, 400, 552, 48)),
    ];
    for (id, class, text, style, bounds) in specs {
        if !add_control(hwnd, state, id, class, text, style, bounds) {
            return false;
        }
    }
    // Use Win32's maximum edit length; never truncate addresses or credentials.
    for id in [KEY, BASE] {
        SendMessageW(control(state, id), EM_SETLIMITTEXT, 0x7fff_fffe, 0);
    }
    SendMessageW(control(state, MODEL), CB_LIMITTEXT, 0x7fff_fffe, 0);
    for value in ApiProtocol::ALL {
        SendMessageW(control(state, PROTOCOL), CB_ADDSTRING, 0, wide(value.label()).as_ptr() as LPARAM);
    }
    SendMessageW(control(state, PROTOCOL), CB_SETCURSEL, 0, 0);
    refresh_enabled(state);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protocol_labels_are_stable() {
        assert_eq!(ApiProtocol::from_label("Responses"), Some(ApiProtocol::Responses));
    }
    #[test]
    fn status_starts_unknown_and_is_not_window_visibility() {
        assert!(current_status().is_none());
    }
}
