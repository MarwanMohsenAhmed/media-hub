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

use crate::theme::{RADIUS_MD, SP_LG, SP_SM, Theme};

/// Skeleton cards shown while a view loads.
pub fn skeleton_grid(theme: Theme) -> AnyElement {
    let mut cards = div().flex().flex_wrap().gap(px(SP_LG));
    for _ in 0..6 {
        cards = cards.child(
            div()
                .flex()
                .flex_col()
                .gap(px(SP_SM))
                .w(px(280.))
                .child(
                    div()
                        .w_full()
                        .h(px(158.))
                        .rounded(px(RADIUS_MD))
                        .bg(theme.thumb),
                )
                .child(
                    div()
                        .h(px(14.))
                        .w(px(240.))
                        .rounded(px(7.))
                        .bg(theme.card_hover),
                )
                .child(div().h(px(12.)).w(px(150.)).rounded(px(6.)).bg(theme.card)),
        );
    }
    cards.into_any_element()
}
