//! Stage views. Each renders one route from UiState and calls
//! AppShell controllers; fetching lives in the engines.

pub mod channel;
pub mod downloads;
pub mod home;
pub mod library;
pub mod playlist;
pub mod search;
pub mod settings;
pub mod watch;

use gpui::{AnyElement, Rgba, div, prelude::*, px};

use crate::theme::{RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, SP_XS, Theme};

fn pulse_color(base: Rgba, pulse: bool) -> Rgba {
    if pulse { base.alpha(0.65) } else { base }
}

fn skeleton_card(theme: Theme, pulse: bool) -> AnyElement {
    let thumb = pulse_color(theme.thumb, pulse);
    let line_hi = pulse_color(theme.card_hover, pulse);
    let line_lo = pulse_color(theme.card, pulse);
    div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .w(px(312.))
        .child(div().w_full().h(px(176.)).rounded(px(RADIUS_LG)).bg(thumb))
        .child(
            div()
                .flex()
                .gap(px(SP_MD))
                .child(div().w(px(36.)).h(px(36.)).rounded(px(999.)).bg(line_lo))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SP_SM))
                        .flex_1()
                        .child(div().h(px(14.)).w(px(236.)).rounded(px(4.)).bg(line_hi))
                        .child(div().h(px(12.)).w(px(160.)).rounded(px(4.)).bg(line_lo))
                        .child(div().h(px(11.)).w(px(110.)).rounded(px(4.)).bg(line_lo)),
                ),
        )
        .into_any_element()
}

/// Home feed skeleton: 8 YouTube 312x176 video cards.
pub fn skeleton_home(theme: Theme, pulse: bool) -> AnyElement {
    let cards: Vec<AnyElement> = (0..8).map(|_| skeleton_card(theme, pulse)).collect();
    div()
        .flex()
        .flex_wrap()
        .gap(px(SP_LG))
        .children(cards)
        .into_any_element()
}

/// Search skeleton: 2 wide channel/playlist rows + 4 video cards.
pub fn skeleton_search(theme: Theme, pulse: bool) -> AnyElement {
    let hi = pulse_color(theme.card_hover, pulse);
    let lo = pulse_color(theme.card, pulse);
    let rows: Vec<AnyElement> = (0..2)
        .map(|_| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .p(px(SP_LG))
                .rounded(px(RADIUS_LG))
                .bg(theme.elevated)
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SP_SM))
                        .child(div().h(px(16.)).w(px(220.)).rounded(px(4.)).bg(hi))
                        .child(div().h(px(12.)).w(px(360.)).rounded(px(4.)).bg(lo)),
                )
                .child(div().h(px(30.)).w(px(92.)).rounded(px(999.)).bg(lo))
                .into_any_element()
        })
        .collect();
    let cards: Vec<AnyElement> = (0..4).map(|_| skeleton_card(theme, pulse)).collect();
    div()
        .flex()
        .flex_col()
        .gap(px(SP_LG))
        .children(rows)
        .child(div().flex().flex_wrap().gap(px(SP_LG)).children(cards))
        .into_any_element()
}

/// Channel page skeleton: avatar banner header card + 6 video cards.
pub fn skeleton_channel(theme: Theme, pulse: bool) -> AnyElement {
    let hi = pulse_color(theme.card_hover, pulse);
    let lo = pulse_color(theme.card, pulse);
    let cards: Vec<AnyElement> = (0..6).map(|_| skeleton_card(theme, pulse)).collect();
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(SP_LG))
                .p(px(20.))
                .rounded(px(RADIUS_LG))
                .bg(theme.elevated)
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(20.))
                        .child(div().w(px(80.)).h(px(80.)).rounded(px(999.)).bg(hi))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(SP_SM))
                                .child(div().h(px(22.)).w(px(220.)).rounded(px(6.)).bg(hi))
                                .child(div().h(px(13.)).w(px(140.)).rounded(px(4.)).bg(lo))
                                .child(div().h(px(13.)).w(px(340.)).rounded(px(4.)).bg(lo)),
                        ),
                )
                .child(div().h(px(38.)).w(px(118.)).rounded(px(999.)).bg(hi)),
        )
        .child(div().flex().flex_wrap().gap(px(SP_LG)).children(cards))
        .into_any_element()
}

/// Playlist page skeleton: playlist header card + 6 video cards.
pub fn skeleton_playlist(theme: Theme, pulse: bool) -> AnyElement {
    let hi = pulse_color(theme.card_hover, pulse);
    let lo = pulse_color(theme.card, pulse);
    let cards: Vec<AnyElement> = (0..6).map(|_| skeleton_card(theme, pulse)).collect();
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(SP_LG))
                .p(px(20.))
                .rounded(px(RADIUS_LG))
                .bg(theme.elevated)
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SP_SM))
                        .child(div().h(px(24.)).w(px(300.)).rounded(px(6.)).bg(hi))
                        .child(div().h(px(14.)).w(px(180.)).rounded(px(4.)).bg(lo)),
                )
                .child(div().h(px(40.)).w(px(144.)).rounded(px(999.)).bg(hi)),
        )
        .child(div().flex().flex_wrap().gap(px(SP_LG)).children(cards))
        .into_any_element()
}

/// Authentic 2-column YouTube Watch skeleton: 400px hero + meta +
/// presets + description on the left, 5 horizontal Up Next rows on the right.
pub fn skeleton_watch(theme: Theme, pulse: bool) -> AnyElement {
    let thumb = pulse_color(theme.thumb, pulse);
    let hi = pulse_color(theme.card_hover, pulse);
    let lo = pulse_color(theme.card, pulse);

    let preset_pills: Vec<AnyElement> = (0..5)
        .map(|_| {
            div()
                .h(px(34.))
                .w(px(108.))
                .rounded(px(999.))
                .bg(lo)
                .into_any_element()
        })
        .collect();

    let related_rows: Vec<AnyElement> = (0..5)
        .map(|_| {
            div()
                .flex()
                .gap(px(SP_SM))
                .p(px(SP_XS))
                .child(
                    div()
                        .w(px(168.))
                        .h(px(94.))
                        .flex_none()
                        .rounded(px(RADIUS_SM))
                        .bg(thumb),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SP_SM))
                        .flex_1()
                        .child(div().h(px(14.)).w_full().rounded(px(4.)).bg(hi))
                        .child(div().h(px(14.)).w(px(130.)).rounded(px(4.)).bg(hi))
                        .child(div().h(px(11.)).w(px(100.)).rounded(px(4.)).bg(lo)),
                )
                .into_any_element()
        })
        .collect();

    div()
        .flex()
        .items_start()
        .gap(px(24.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(SP_MD))
                .flex_1()
                .min_w(px(520.))
                .child(div().w_full().h(px(400.)).rounded(px(RADIUS_LG)).bg(thumb))
                .child(div().h(px(22.)).w(px(460.)).rounded(px(6.)).bg(hi))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(SP_MD))
                                .child(div().w(px(40.)).h(px(40.)).rounded(px(999.)).bg(hi))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.))
                                        .child(div().h(px(14.)).w(px(140.)).rounded(px(4.)).bg(hi))
                                        .child(div().h(px(11.)).w(px(90.)).rounded(px(4.)).bg(lo)),
                                )
                                .child(div().h(px(36.)).w(px(104.)).rounded(px(999.)).bg(hi)),
                        )
                        .child(div().h(px(36.)).w(px(140.)).rounded(px(999.)).bg(lo)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(SP_SM))
                        .p(px(SP_MD))
                        .rounded(px(RADIUS_LG))
                        .bg(theme.elevated)
                        .border_1()
                        .border_color(theme.border)
                        .children(preset_pills),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SP_SM))
                        .p(px(SP_MD))
                        .rounded(px(RADIUS_LG))
                        .bg(theme.card)
                        .child(div().h(px(14.)).w(px(220.)).rounded(px(4.)).bg(hi))
                        .child(div().h(px(12.)).w_full().rounded(px(4.)).bg(thumb))
                        .child(div().h(px(12.)).w(px(360.)).rounded(px(4.)).bg(thumb)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(SP_SM))
                .w(px(360.))
                .flex_none()
                .child(div().h(px(16.)).w(px(130.)).rounded(px(4.)).bg(hi))
                .children(related_rows),
        )
        .into_any_element()
}

/// External URL probe skeleton: single media-probe card with
/// preset pills and format list placeholders (not a video grid).
pub fn skeleton_external(theme: Theme, pulse: bool) -> AnyElement {
    let hi = pulse_color(theme.card_hover, pulse);
    let lo = pulse_color(theme.card, pulse);
    let presets: Vec<AnyElement> = (0..5)
        .map(|_| {
            div()
                .h(px(34.))
                .w(px(116.))
                .rounded(px(999.))
                .bg(lo)
                .into_any_element()
        })
        .collect();
    let formats: Vec<AnyElement> = (0..8)
        .map(|_| {
            div()
                .h(px(32.))
                .w(px(150.))
                .rounded(px(RADIUS_MD))
                .bg(lo)
                .into_any_element()
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .p(px(20.))
        .rounded(px(RADIUS_LG))
        .bg(theme.elevated)
        .border_1()
        .border_color(theme.border)
        .child(div().h(px(22.)).w(px(380.)).rounded(px(6.)).bg(hi))
        .child(div().h(px(14.)).w(px(180.)).rounded(px(4.)).bg(lo))
        .child(div().h(px(12.)).w(px(460.)).rounded(px(4.)).bg(lo))
        .child(div().flex().flex_wrap().gap(px(SP_SM)).children(presets))
        .child(div().h(px(14.)).w(px(120.)).rounded(px(4.)).bg(hi))
        .child(div().flex().flex_wrap().gap(px(SP_SM)).children(formats))
        .into_any_element()
}
