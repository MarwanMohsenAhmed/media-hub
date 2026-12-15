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

use gpui::{AnyElement, div, prelude::*, px};

use crate::theme::{RADIUS_LG, SP_LG, SP_MD, SP_SM, Theme};

/// Skeleton cards matching the 312x176 YouTube video card grid.
pub fn skeleton_grid(theme: Theme) -> AnyElement {
    let mut cards = div().flex().flex_wrap().gap(px(SP_LG));
    for _ in 0..8 {
        cards = cards.child(
            div()
                .flex()
                .flex_col()
                .gap(px(SP_MD))
                .w(px(312.))
                .child(
                    div()
                        .w_full()
                        .h(px(176.))
                        .rounded(px(RADIUS_LG))
                        .bg(theme.thumb),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(SP_MD))
                        .child(div().w(px(36.)).h(px(36.)).rounded(px(999.)).bg(theme.card))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(SP_SM))
                                .flex_1()
                                .child(
                                    div()
                                        .h(px(14.))
                                        .w(px(236.))
                                        .rounded(px(4.))
                                        .bg(theme.card_hover),
                                )
                                .child(div().h(px(12.)).w(px(150.)).rounded(px(4.)).bg(theme.card)),
                        ),
                ),
        );
    }
    cards.into_any_element()
}
