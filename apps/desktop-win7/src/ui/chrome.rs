//! Custom-drawn main window chrome painting and owner-draw button/session-row dispatch.

use super::super::{layout, paint, theme, widgets};
use super::{read_control, Appearance, Window};
use layout::*;
use paint::{Buffer, Canvas, Icon};
use theme::{ButtonVariant, ThemeMode};
use widgets::{draw_owner_button, draw_session_item, sys_rgb, ButtonSpec};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::*,
    UI::{
        Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODT_BUTTON, ODT_LISTBOX},
        WindowsAndMessaging::*,
    },
};

impl Window {
    pub(super) unsafe fn draw_item(&self, dis: &DRAWITEMSTRUCT) -> isize {
        match dis.CtlType {
            ODT_BUTTON => {
                let id = dis.CtlID as usize;
                let label = read_control(dis.hwndItem);
                let p = &self.appearance.palette;
                let (variant, icon, badge, badge_warn, surface_bg) = match id {
                    NEW => (
                        ButtonVariant::Primary,
                        Some(Icon::Plus),
                        None,
                        false,
                        p.sidebar,
                    ),
                    SEARCH => (
                        ButtonVariant::Secondary,
                        Some(Icon::Search),
                        None,
                        false,
                        p.sidebar,
                    ),
                    SKILLS => (
                        ButtonVariant::Secondary,
                        Some(Icon::Sparkles),
                        None,
                        false,
                        p.sidebar,
                    ),
                    REFRESH => (
                        ButtonVariant::Ghost,
                        Some(Icon::Refresh),
                        None,
                        false,
                        p.sidebar,
                    ),
                    RENAME => (
                        ButtonVariant::Ghost,
                        Some(Icon::Rename),
                        None,
                        false,
                        p.sidebar,
                    ),
                    DELETE => (
                        ButtonVariant::Danger,
                        Some(Icon::Trash),
                        None,
                        false,
                        p.sidebar,
                    ),
                    THEME_TOGGLE => (
                        ButtonVariant::Ghost,
                        Some(match self.appearance.mode {
                            ThemeMode::Light => Icon::Moon,
                            ThemeMode::Dark => Icon::Sun,
                        }),
                        None,
                        false,
                        p.sidebar,
                    ),
                    OLDER => (
                        ButtonVariant::Pill,
                        Some(Icon::History),
                        None,
                        false,
                        p.header,
                    ),
                    PREVIEW => (
                        ButtonVariant::Pill,
                        Some(Icon::Paperclip),
                        Some(self.draft_attachment_count()),
                        false,
                        p.header,
                    ),
                    INTERACTIONS => (
                        ButtonVariant::Pill,
                        Some(Icon::Shield),
                        Some(self.pending_interaction_count()),
                        true,
                        p.header,
                    ),
                    SETTINGS => (
                        ButtonVariant::Secondary,
                        Some(Icon::Settings),
                        None,
                        false,
                        p.header,
                    ),
                    SEND => (
                        ButtonVariant::Primary,
                        Some(Icon::Send),
                        None,
                        false,
                        p.surface,
                    ),
                    _ => (ButtonVariant::Secondary, None, None, false, p.canvas),
                };
                draw_owner_button(
                    dis,
                    ButtonSpec {
                        variant,
                        icon,
                        badge,
                        badge_warn,
                        align_left: false,
                        surface_bg,
                    },
                    &label,
                    p,
                    &self.appearance.fonts,
                    self.appearance.dpi,
                    self.appearance.high_contrast,
                );
                1
            }
            ODT_LISTBOX if dis.CtlID as usize == SESSIONS => {
                let index = dis.itemID as usize;
                let title = self
                    .model
                    .sessions
                    .get(index)
                    .and_then(|s| s.title.as_deref())
                    .unwrap_or("未命名会话");
                draw_session_item(
                    dis,
                    title,
                    &self.appearance.palette,
                    &self.appearance.fonts,
                    self.appearance.dpi,
                    self.appearance.high_contrast,
                );
                1
            }
            _ => 0,
        }
    }

    pub(super) unsafe fn measure_item(&self, mis: &mut MEASUREITEMSTRUCT) -> isize {
        if mis.CtlType == ODT_LISTBOX && mis.CtlID as usize == SESSIONS {
            mis.itemHeight = layout::scale(38, self.appearance.dpi) as u32;
            return 1;
        }
        0
    }
}

impl Appearance {
    pub unsafe fn paint_chrome(&self, hwnd: HWND) {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let target = BeginPaint(hwnd, &mut ps);
        if target.is_null() {
            return;
        }
        let mut client = std::mem::zeroed();
        GetClientRect(hwnd, &mut client);
        let w = (client.right - client.left).max(1);
        let h = (client.bottom - client.top).max(1);

        if let Some(buffer) = Buffer::new(target, w, h) {
            let canvas = Canvas::new(buffer.dc);
            let regions = layout::chrome(w, h, self.dpi);
            let p = &self.palette;
            let (sidebar, header, canvas_bg, surface, subtle, border, accent) =
                if self.high_contrast {
                    (
                        sys_rgb(COLOR_BTNFACE),
                        sys_rgb(COLOR_BTNFACE),
                        sys_rgb(COLOR_BTNFACE),
                        sys_rgb(COLOR_WINDOW),
                        sys_rgb(COLOR_WINDOW),
                        sys_rgb(COLOR_WINDOWTEXT),
                        sys_rgb(COLOR_HIGHLIGHT),
                    )
                } else {
                    (
                        p.sidebar,
                        p.header,
                        p.canvas,
                        p.surface,
                        p.surface_subtle,
                        p.border,
                        p.accent,
                    )
                };

            canvas.fill_rect(
                RECT {
                    left: 0,
                    top: 0,
                    right: regions.sidebar_right,
                    bottom: h,
                },
                sidebar,
            );
            canvas.draw_line(
                regions.sidebar_right,
                0,
                regions.sidebar_right,
                h,
                1.0,
                border,
            );

            canvas.draw_icon(
                Icon::Brand,
                layout::scale(27, self.dpi),
                layout::scale(31, self.dpi),
                layout::scale(22, self.dpi),
                accent,
            );

            canvas.fill_rect(
                RECT {
                    left: regions.sidebar_right + 1,
                    top: 0,
                    right: w,
                    bottom: regions.header_bottom,
                },
                header,
            );
            canvas.draw_line(
                regions.sidebar_right + 1,
                regions.header_bottom,
                w,
                regions.header_bottom,
                1.0,
                border,
            );

            canvas.fill_rect(
                RECT {
                    left: regions.sidebar_right + 1,
                    top: regions.header_bottom + 1,
                    right: w,
                    bottom: h,
                },
                canvas_bg,
            );

            let dir_b = regions.directory_pill;
            canvas.card(
                RECT {
                    left: dir_b.x,
                    top: dir_b.y,
                    right: dir_b.x + dir_b.width,
                    bottom: dir_b.y + dir_b.height,
                },
                layout::scale(8, self.dpi),
                subtle,
                border,
            );

            let comp_b = regions.composer_card;
            let comp_rect = RECT {
                left: comp_b.x,
                top: comp_b.y,
                right: comp_b.x + comp_b.width,
                bottom: comp_b.y + comp_b.height,
            };
            let comp_border = if self.editor_focused {
                accent
            } else if self.high_contrast {
                border
            } else {
                p.border_strong
            };
            canvas.fill_round_rect(comp_rect, layout::scale(14, self.dpi), surface);
            canvas.stroke_round_rect(
                comp_rect,
                layout::scale(14, self.dpi),
                if self.editor_focused { 1.6 } else { 1.0 },
                comp_border,
            );
            let divider_y = comp_rect.bottom - layout::scale(46, self.dpi);
            canvas.draw_line(
                comp_rect.left + layout::scale(14, self.dpi),
                divider_y,
                comp_rect.right - layout::scale(14, self.dpi),
                divider_y,
                1.0,
                border,
            );

            buffer.blit(target, 0, 0);
        }
        EndPaint(hwnd, &ps);
    }
}
