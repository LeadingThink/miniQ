//! Custom-drawn ChatView window and input dispatch.

use super::{
    chat_paint::{paint_messages, paint_welcome, TranscriptLayouts},
    chat_text::{position_at, Selection, TextHit},
    layout::{scale, PREVIEW},
    paint::{wide, Buffer, Canvas, FontSet},
    theme::Palette,
    transcript_model::MessageCard,
    widgets::{copy_text_to_clipboard, sys_rgb},
};
use std::{
    borrow::Cow,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{
            GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE,
            TRACKMOUSEEVENT, VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_MENU, VK_NEXT,
            VK_PRIOR, VK_SHIFT, VK_UP,
        },
        WindowsAndMessaging::*,
    },
};

const CLASS_NAME: &str = "miniQWin7ChatCanvas";
const WM_MOUSE_LEAVE: u32 = 0x02A3;
const SELECTION_TIMER: usize = 1;
pub const WM_CHAT_COPIED: u32 = WM_APP + 91;

#[derive(Clone)]
pub(super) enum HitAction {
    Copy { id: String, text: String },
    OpenAttachment,
    TriggerCommand(usize),
}

pub(super) struct HitTarget {
    pub rect: RECT,
    pub action: HitAction,
}

pub(super) struct ChatState {
    pub owner: HWND,
    pub cards: Vec<MessageCard>,
    pub plain_text: String,
    pub palette: Palette,
    pub high_contrast: bool,
    pub dpi: i32,
    pub fonts: FontSet,
    pub scroll_y: i32,
    pub content_height: i32,
    pub viewport_height: i32,
    pub stick_bottom: bool,
    pub dragging_thumb: bool,
    pub drag_grab_y: i32,
    pub thumb_rect: RECT,
    pub hover_index: Option<usize>,
    pub hover_thumb: bool,
    pub tracking_mouse: bool,
    pub copied: Option<(String, Instant)>,
    pub hits: Vec<HitTarget>,
    pub text_hits: Vec<TextHit>,
    pub text_layouts: TranscriptLayouts,
    pub selection: Option<Selection>,
    selection_drag: Option<(i32, i32)>,
    hover_text: bool,
}

impl ChatState {
    unsafe fn new(owner: HWND, palette: Palette, dpi: i32, high_contrast: bool) -> Self {
        Self {
            owner,
            cards: Vec::new(),
            plain_text: String::new(),
            palette,
            high_contrast,
            dpi,
            fonts: FontSet::new(dpi),
            scroll_y: 0,
            content_height: 0,
            viewport_height: 1,
            stick_bottom: true,
            dragging_thumb: false,
            drag_grab_y: 0,
            thumb_rect: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            hover_index: None,
            hover_thumb: false,
            tracking_mouse: false,
            copied: None,
            hits: Vec::new(),
            text_hits: Vec::new(),
            text_layouts: TranscriptLayouts::default(),
            selection: None,
            selection_drag: None,
            hover_text: false,
        }
    }

    pub(super) fn max_scroll(&self) -> i32 {
        (self.content_height - self.viewport_height).max(0)
    }

    pub(super) fn clamp_scroll(&mut self) {
        let max = self.max_scroll();
        if self.stick_bottom {
            self.scroll_y = max;
        } else {
            self.scroll_y = self.scroll_y.clamp(0, max);
            if self.selection_drag.is_none()
                && max > 0
                && self.scroll_y >= max - scale(16, self.dpi)
            {
                self.stick_bottom = true;
            }
        }
    }

    fn scroll_by(&mut self, delta: i32) {
        let max = self.max_scroll();
        (self.scroll_y, self.stick_bottom) =
            scroll_position(self.scroll_y, delta, max, scale(12, self.dpi));
    }

    fn copy_payload(&self, whole_transcript: bool) -> Option<Cow<'_, str>> {
        if whole_transcript {
            return (!self.plain_text.is_empty()).then_some(Cow::Borrowed(&self.plain_text));
        }
        self.selection
            .and_then(|selection| selection.text(&self.cards))
            .map(|text| Cow::Owned(text.replace('\n', "\r\n")))
    }

    pub(super) fn is_copied(&self, id: &str) -> bool {
        self.copied
            .as_ref()
            .is_some_and(|(key, at)| key == id && at.elapsed() < Duration::from_millis(1800))
    }
}

pub unsafe fn create(
    owner: HWND,
    id: usize,
    palette: Palette,
    dpi: i32,
    high_contrast: bool,
) -> HWND {
    let instance = GetModuleHandleW(null());
    let class = wide(CLASS_NAME);
    let mut existing: WNDCLASSW = std::mem::zeroed();
    if GetClassInfoW(instance, class.as_ptr(), &mut existing) == 0 {
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
    }
    let state = Box::new(ChatState::new(owner, palette, dpi, high_contrast));
    CreateWindowExW(
        0,
        class.as_ptr(),
        wide("").as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPCHILDREN,
        0,
        0,
        0,
        0,
        owner,
        id as _,
        instance,
        Box::into_raw(state).cast(),
    )
}

pub unsafe fn update(hwnd: HWND, cards: Vec<MessageCard>, plain_text: String, reset_scroll: bool) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ChatState;
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;
    let mut release_capture = false;
    if reset_scroll
        || state
            .selection
            .is_some_and(|s| !s.survives(&state.cards, &cards))
    {
        state.selection = None;
        if state.selection_drag.take().is_some() {
            KillTimer(hwnd, SELECTION_TIMER);
            release_capture = true;
        }
    }
    state.text_hits.clear();
    state.hits.clear();
    state
        .text_layouts
        .retain_unchanged_prefix(&state.cards, &cards);
    state.cards = cards;
    state.plain_text = plain_text;
    if reset_scroll {
        state.stick_bottom = true;
    }
    InvalidateRect(hwnd, null(), 0);
    if release_capture {
        ReleaseCapture();
    }
}

pub unsafe fn set_theme(hwnd: HWND, palette: Palette, high_contrast: bool) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ChatState;
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;
    state.palette = palette;
    state.high_contrast = high_contrast;
    InvalidateRect(hwnd, null(), 0);
}

pub unsafe fn plain_text(hwnd: HWND) -> String {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ChatState;
    if ptr.is_null() {
        return String::new();
    }
    (*ptr).plain_text.clone()
}

pub unsafe fn tick(hwnd: HWND) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ChatState;
    if ptr.is_null() {
        return;
    }
    let state = &mut *ptr;
    if let Some((_, at)) = &state.copied {
        if at.elapsed() >= Duration::from_millis(1800) {
            state.copied = None;
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ChatState;
    if message == WM_NCDESTROY {
        if !ptr.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
        }
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    if ptr.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let state = &mut *ptr;

    match message {
        WM_ERASEBKGND => 1,
        WM_SIZE => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_PAINT => {
            paint(hwnd, state);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) as u16) as i16;
            let step = scale(42, state.dpi);
            state.scroll_by(-i32::from(delta) * step / 120);
            if state.selection_drag.is_some() {
                state.stick_bottom = false;
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_MOUSEMOVE => {
            on_mouse_move(hwnd, state, lparam);
            0
        }
        WM_MOUSE_LEAVE => {
            state.tracking_mouse = false;
            state.hover_text = false;
            if state.hover_index.is_some() || state.hover_thumb {
                state.hover_index = None;
                state.hover_thumb = false;
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_SETCURSOR => {
            let cursor = if state.hover_index.is_some() || state.hover_thumb {
                IDC_HAND
            } else if state.hover_text || state.selection_drag.is_some() {
                IDC_IBEAM
            } else {
                IDC_ARROW
            };
            SetCursor(LoadCursorW(null_mut(), cursor));
            1
        }
        WM_LBUTTONDOWN => {
            on_mouse_down(hwnd, state, lparam);
            0
        }
        WM_LBUTTONUP => {
            if state.selection_drag.is_some() {
                let (x, y) = mouse_point(lparam);
                extend_selection(state, x, y);
                InvalidateRect(hwnd, null(), 0);
            }
            if stop_drag(hwnd, state) {
                ReleaseCapture();
            }
            0
        }
        WM_CAPTURECHANGED => {
            stop_drag(hwnd, state);
            0
        }
        WM_TIMER if wparam == SELECTION_TIMER => {
            if let Some((_, y)) = state.selection_drag {
                let delta = if y < 0 {
                    -scale(22, state.dpi)
                } else if y >= state.viewport_height {
                    scale(22, state.dpi)
                } else {
                    0
                };
                if delta != 0 {
                    let old = state.scroll_y;
                    state.scroll_by(delta);
                    state.stick_bottom = false;
                    if old != state.scroll_y {
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
            }
            0
        }
        WM_COPY => {
            copy_selection(state, false);
            0
        }
        WM_KEYDOWN => on_key_down(hwnd, state, wparam, lparam),
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

fn mouse_point(lparam: LPARAM) -> (i32, i32) {
    (lparam as i16 as i32, (lparam >> 16) as i16 as i32)
}

unsafe fn stop_drag(hwnd: HWND, state: &mut ChatState) -> bool {
    let thumb = std::mem::take(&mut state.dragging_thumb);
    let selection = state.selection_drag.take().is_some();
    if selection {
        KillTimer(hwnd, SELECTION_TIMER);
    }
    thumb || selection
}

fn extend_selection(state: &mut ChatState, x: i32, y: i32) -> bool {
    let y = y.clamp(0, state.viewport_height - 1);
    if let (Some(selection), Some(end)) = (
        &mut state.selection,
        position_at(&state.text_hits, x, y, true),
    ) {
        if selection.1 != end {
            selection.1 = end;
            return true;
        }
    }
    false
}

unsafe fn on_mouse_move(hwnd: HWND, state: &mut ChatState, lparam: LPARAM) {
    let (x, y) = mouse_point(lparam);
    if !state.tracking_mouse {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        TrackMouseEvent(&mut tme);
        state.tracking_mouse = true;
    }
    if state.dragging_thumb {
        let track_h = (state.viewport_height - scale(16, state.dpi)).max(1);
        let thumb_h = (state.thumb_rect.bottom - state.thumb_rect.top).max(1);
        let movable = (track_h - thumb_h).max(1);
        let top = (y - state.drag_grab_y - scale(8, state.dpi)).clamp(0, movable);
        state.scroll_y = ((top as i64 * state.max_scroll() as i64) / movable as i64) as i32;
        state.stick_bottom = state.scroll_y >= state.max_scroll() - scale(12, state.dpi);
        InvalidateRect(hwnd, null(), 0);
        return;
    }
    if state.selection_drag.is_some() {
        state.selection_drag = Some((x, y));
        if extend_selection(state, x, y) {
            InvalidateRect(hwnd, null(), 0);
        }
        return;
    }
    let next_hit = state.hits.iter().position(|h| pt_in_rect(&h.rect, x, y));
    let next_thumb = state.max_scroll() > 0 && pt_in_rect(&thumb_hit_rect(state), x, y);
    state.hover_text =
        !next_thumb && next_hit.is_none() && position_at(&state.text_hits, x, y, false).is_some();
    SetCursor(LoadCursorW(
        null_mut(),
        if next_thumb || next_hit.is_some() {
            IDC_HAND
        } else if state.hover_text {
            IDC_IBEAM
        } else {
            IDC_ARROW
        },
    ));
    if next_hit != state.hover_index || next_thumb != state.hover_thumb {
        state.hover_index = next_hit;
        state.hover_thumb = next_thumb;
        InvalidateRect(hwnd, null(), 0);
    }
}

unsafe fn on_mouse_down(hwnd: HWND, state: &mut ChatState, lparam: LPARAM) {
    SetFocus(hwnd);
    let (x, y) = mouse_point(lparam);
    if state.max_scroll() > 0 && pt_in_rect(&thumb_hit_rect(state), x, y) {
        state.dragging_thumb = true;
        state.drag_grab_y = y - state.thumb_rect.top;
        SetCapture(hwnd);
        return;
    }
    if let Some(hit) = state.hits.iter().find(|h| pt_in_rect(&h.rect, x, y)) {
        match hit.action.clone() {
            HitAction::Copy { id, text } => {
                if copy_text_to_clipboard(state.owner, &text) {
                    state.copied = Some((id, Instant::now()));
                    PostMessageW(state.owner, WM_CHAT_COPIED, 0, 0);
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            HitAction::OpenAttachment => {
                PostMessageW(state.owner, WM_COMMAND, PREVIEW, 0);
            }
            HitAction::TriggerCommand(cmd) => {
                PostMessageW(state.owner, WM_COMMAND, cmd, 0);
            }
        }
        return;
    }
    let had_selection = state.selection.take().is_some();
    if let Some(start) = position_at(&state.text_hits, x, y, false) {
        state.selection = Some(Selection(start, start));
        state.selection_drag = Some((x, y));
        state.stick_bottom = false;
        SetCapture(hwnd);
        SetTimer(hwnd, SELECTION_TIMER, 45, None);
    }
    if had_selection {
        InvalidateRect(hwnd, null(), 0);
    }
}

unsafe fn copy_selection(state: &ChatState, whole_transcript: bool) {
    if let Some(text) = state.copy_payload(whole_transcript) {
        if copy_text_to_clipboard(state.owner, &text) {
            PostMessageW(
                state.owner,
                WM_CHAT_COPIED,
                usize::from(whole_transcript),
                0,
            );
        }
    }
}

unsafe fn on_key_down(
    hwnd: HWND,
    state: &mut ChatState,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let down = |key| GetKeyState(key as i32) < 0;
    let ctrl = down(VK_CONTROL) && !down(VK_MENU);
    match wparam as u16 {
        code if ctrl && code == b'C' as u16 => copy_selection(state, down(VK_SHIFT)),
        code if ctrl && code == b'A' as u16 => {
            state.selection = Selection::all(&state.cards);
            InvalidateRect(hwnd, null(), 0);
            if stop_drag(hwnd, state) {
                ReleaseCapture();
            }
        }
        VK_ESCAPE if state.selection.is_some() => {
            state.selection = None;
            InvalidateRect(hwnd, null(), 0);
            if stop_drag(hwnd, state) {
                ReleaseCapture();
            }
        }
        VK_UP => {
            state.scroll_by(-scale(48, state.dpi));
            InvalidateRect(hwnd, null(), 0);
        }
        VK_DOWN => {
            state.scroll_by(scale(48, state.dpi));
            InvalidateRect(hwnd, null(), 0);
        }
        VK_PRIOR => {
            state.scroll_by(-(state.viewport_height * 4 / 5).max(scale(80, state.dpi)));
            InvalidateRect(hwnd, null(), 0);
        }
        VK_NEXT => {
            state.scroll_by((state.viewport_height * 4 / 5).max(scale(80, state.dpi)));
            InvalidateRect(hwnd, null(), 0);
        }
        VK_HOME => {
            state.stick_bottom = false;
            state.scroll_y = 0;
            InvalidateRect(hwnd, null(), 0);
        }
        VK_END => {
            state.stick_bottom = true;
            state.clamp_scroll();
            InvalidateRect(hwnd, null(), 0);
        }
        _ => return DefWindowProcW(hwnd, WM_KEYDOWN, wparam, lparam),
    }
    0
}

fn pt_in_rect(rect: &RECT, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

fn scroll_position(current: i32, delta: i32, max: i32, bottom_margin: i32) -> (i32, bool) {
    if max <= 0 {
        return (0, true);
    }
    let position = (current + delta).clamp(0, max);
    (position, position >= max - bottom_margin)
}

fn thumb_hit_rect(state: &ChatState) -> RECT {
    RECT {
        left: state.thumb_rect.left - scale(12, state.dpi),
        top: state.thumb_rect.top,
        right: state.thumb_rect.right + scale(6, state.dpi),
        bottom: state.thumb_rect.bottom,
    }
}

#[cfg(test)]
pub(super) unsafe fn test_scroll_state(hwnd: HWND) -> (i32, i32, RECT) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ChatState;
    assert!(!ptr.is_null());
    let state = &*ptr;
    (state.scroll_y, state.max_scroll(), thumb_hit_rect(state))
}

#[cfg(test)]
pub(super) unsafe fn test_set_scroll_state(
    hwnd: HWND,
    scroll_y: i32,
    content_height: i32,
    viewport_height: i32,
    thumb_rect: RECT,
) {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ChatState;
    assert!(!ptr.is_null());
    let state = &mut *ptr;
    state.scroll_y = scroll_y;
    state.content_height = content_height;
    state.viewport_height = viewport_height;
    state.stick_bottom = false;
    state.thumb_rect = thumb_rect;
}

unsafe fn paint(hwnd: HWND, state: &mut ChatState) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let target_dc = BeginPaint(hwnd, &mut ps);
    if target_dc.is_null() {
        return;
    }
    let mut rect: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rect);
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);
    state.viewport_height = h;
    state.hits.clear();
    state.text_hits.clear();

    if let Some(buffer) = Buffer::new(target_dc, w, h) {
        let canvas = Canvas::new(buffer.dc);
        let bg = if state.high_contrast {
            sys_rgb(COLOR_WINDOW)
        } else {
            state.palette.canvas
        };
        canvas.fill_rect(
            RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            },
            bg,
        );
        if state.cards.is_empty() {
            state.content_height = h;
            state.scroll_y = 0;
            state.thumb_rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            paint_welcome(&canvas, buffer.dc, state, w, h);
        } else {
            paint_messages(&canvas, buffer.dc, state, w, h);
        }
        buffer.blit(target_dc, 0, 0);
    }
    EndPaint(hwnd, &ps);
    if let Some((x, y)) = state.selection_drag {
        if extend_selection(state, x, y) {
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_position_moves_both_directions_and_clamps_to_content() {
        assert_eq!(super::scroll_position(400, -120, 800, 12), (280, false));
        assert_eq!(super::scroll_position(400, 120, 800, 12), (520, false));
        assert_eq!(super::scroll_position(20, -120, 800, 12), (0, false));
        assert_eq!(super::scroll_position(760, 120, 800, 12), (800, true));
        assert_eq!(super::scroll_position(50, 20, 0, 12), (0, true));
    }

    #[test]
    fn chat_view_native_drag_selects_gdi_text_without_touching_clipboard() {
        use super::super::{chat_text::tests::card, theme::ThemeMode};
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetCapture;

        unsafe {
            let parent = CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                null(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                800,
                500,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!parent.is_null());
            let chat = create(parent, 1, Palette::for_mode(ThemeMode::Light), 144, true);
            assert!(!chat.is_null());
            MoveWindow(chat, 0, 0, 700, 400, 0);
            let cards = vec![card("a", "中文👩‍💻"), card("b", "第二条")];
            update(chat, cards.clone(), "完整会话".into(), true);
            SendMessageW(chat, WM_PAINT, 0, 0);
            let ptr = GetWindowLongPtrW(chat, GWLP_USERDATA) as *mut ChatState;
            assert!(!ptr.is_null());
            assert_eq!((*ptr).copy_payload(false), None);
            assert_eq!((*ptr).copy_payload(true).as_deref(), Some("完整会话"));
            let (first, last) = {
                let hits = &(*ptr).text_hits;
                (hits[0].area, hits[1].area)
            };
            let point = |x: i32, y: i32| ((y as u16 as usize) << 16 | x as u16 as usize) as LPARAM;
            SendMessageW(chat, WM_LBUTTONDOWN, 0, point(first.left, first.top + 1));
            assert_eq!(GetCapture(), chat);
            SendMessageW(chat, WM_MOUSEMOVE, 0, point(last.right, last.top + 1));
            SendMessageW(chat, WM_LBUTTONUP, 0, point(last.right, last.top + 1));
            assert!(GetCapture().is_null());
            assert_eq!(
                (*ptr).copy_payload(false).as_deref(),
                Some("中文👩‍💻\r\n\r\n第二条")
            );
            SendMessageW(chat, WM_PAINT, 0, 0);
            update(chat, cards.clone(), String::new(), false);
            assert!((*ptr).selection.is_some());
            update(chat, cards, String::new(), true);
            assert!((*ptr).selection.is_none());
            DestroyWindow(parent);
        }
    }
}
