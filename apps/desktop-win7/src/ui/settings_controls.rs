use super::*;
use windows_sys::Win32::UI::Controls::EM_SETLIMITTEXT;

pub(super) unsafe fn refresh_enabled(state: &State) {
    let key_status = if state.loading {
        "正在确认已保存密钥状态…"
    } else if !state.loaded {
        "密钥保存状态未知，请重新读取设置"
    } else if state.settings.has_api_key {
        "已保存密钥，同址切换模型无需重填。\r\n输入框空白不代表密钥未保存；原始密钥不回显。"
    } else {
        "未保存密钥，请输入 API 密钥后点击“保存”。"
    };
    set_text(control(state, KEY_STATUS), key_status);
    let editable = state.loaded && !state.loading && !state.saving;
    for id in [BASE, MODEL, KEY, PROTOCOL, CLEAR] {
        EnableWindow(control(state, id), editable as i32);
    }
    EnableWindow(
        control(state, SAVE),
        (editable && state.catalog.is_none()) as i32,
    );
    EnableWindow(
        control(state, LOAD_MODELS),
        (editable && state.catalog.is_none()) as i32,
    );
    EnableWindow(
        control(state, RETRY),
        (!state.loading && !state.saving && state.catalog.is_none()) as i32,
    );
}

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
    if class == "BUTTON" {
        state.style.style_button(child);
    } else {
        state.style.apply_font(child);
    }
    state.controls.push((id, child));
    if class == "EDIT" && !crate::ui::text_edit::install(child) {
        return false;
    }
    if id == MODEL && !crate::ui::text_edit::install_combo(child) {
        return false;
    }
    true
}

pub(super) unsafe fn create_controls(hwnd: HWND, state: &mut State) -> bool {
    let specs = [
        (0, "STATIC", "欢迎使用 miniQ！请设置模型服务，模型名称也可手动输入。", 0, (24, 18, 566, 40)),
        (0, "STATIC", "API 地址", 0, (24, 76, 150, 24)),
        (BASE, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32, (184, 72, 392, 28)),
        (0, "STATIC", "模型", 0, (24, 124, 150, 24)),
        (MODEL, "COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWN as u32 | CBS_AUTOHSCROLL as u32, (184, 120, 392, 240)),
        (0, "STATIC", "API 密钥", 0, (24, 172, 156, 24)),
        (KEY, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_PASSWORD as u32 | ES_AUTOHSCROLL as u32, (184, 168, 392, 28)),
        (KEY_STATUS, "STATIC", "正在确认已保存密钥状态…", 0, (24, 204, 552, 48)),
        (0, "STATIC", "API 协议", 0, (24, 280, 150, 24)),
        (PROTOCOL, "COMBOBOX", "", WS_TABSTOP | CBS_DROPDOWNLIST as u32, (184, 276, 392, 160)),
        (CLEAR, "BUTTON", "保存时删除已保存的 API 密钥", WS_TABSTOP | BS_AUTOCHECKBOX as u32, (184, 320, 392, 28)),
        (LOAD_MODELS, "BUTTON", "查询模型", WS_TABSTOP, (184, 362, 110, 30)),
        (SAVE, "BUTTON", "保存", WS_TABSTOP, (310, 362, 110, 30)),
        (RETRY, "BUTTON", "重新读取设置", WS_TABSTOP, (436, 362, 140, 30)),
        (0, "STATIC", "保存到全局默认，并更新打开设置时的会话；不覆盖其他历史会话。\r\n更换 API 地址必须输入新密钥，或勾选删除已存密钥后保存。", 0, (24, 410, 552, 44)),
        (STATUS, "STATIC", "正在读取设置…", 0, (24, 460, 552, 48)),
        (0, "STATIC", "Token 额度（账户）", 0, (24, 512, 310, 24)),
        (OPEN_USAGE, "BUTTON", "打开在问工作台", WS_TABSTOP, (396, 508, 180, 30)),
        (QUOTA_FIELDS, "STATIC", QUOTA_UNAVAILABLE, 0, (24, 544, 552, 22)),
        (USAGE_STATUS, "STATIC", USAGE_HINT, 0, (24, 566, 552, 22)),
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
        SendMessageW(
            control(state, PROTOCOL),
            CB_ADDSTRING,
            0,
            wide(value.label()).as_ptr() as LPARAM,
        );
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
        assert_eq!(
            ApiProtocol::from_label("Responses"),
            Some(ApiProtocol::Responses)
        );
    }
    #[test]
    fn status_starts_unknown_and_is_not_window_visibility() {
        assert!(current_status().is_none());
    }
}
