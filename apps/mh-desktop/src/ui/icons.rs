//! Unified stroke icon set drawn on GPUI canvas: one style, one
//! stroke width, one grid for every icon in the app. No emoji or
//! text glyphs anywhere in the chrome.

use gpui::{Bounds, PathBuilder, Pixels, Rgba, Styled, canvas, point, px};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Menu,
    Home,
    Download,
    Library,
    Settings,
    Refresh,
    Search,
    Play,
    External,
    Globe,
    List,
    Pause,
    Close,
    Folder,
    Trash,
    Check,
    WindowMinimize,
    WindowMaximize,
    WindowRestore,
    WindowClose,
    Palette,
    Plus,
    ChevronDown,
    ChevronRight,
}

type Pt = (f32, f32);

fn lines(icon: Icon) -> Vec<Vec<Pt>> {
    match icon {
        Icon::Menu => vec![
            vec![(3., 6.), (17., 6.)],
            vec![(3., 10.), (17., 10.)],
            vec![(3., 14.), (17., 14.)],
        ],
        Icon::Home => vec![
            vec![(3., 10.), (10., 3.), (17., 10.)],
            vec![(5., 8.5), (5., 17.), (15., 17.), (15., 8.5)],
        ],
        Icon::Download => vec![
            vec![(10., 3.), (10., 13.)],
            vec![(5.5, 9.), (10., 13.5), (14.5, 9.)],
            vec![(3.5, 16.5), (16.5, 16.5)],
        ],
        Icon::Library => vec![
            vec![(3.5, 3.5), (9., 3.5), (9., 9.), (3.5, 9.), (3.5, 3.5)],
            vec![(11., 3.5), (16.5, 3.5), (16.5, 9.), (11., 9.), (11., 3.5)],
            vec![(3.5, 11.), (9., 11.), (9., 16.5), (3.5, 16.5), (3.5, 11.)],
            vec![
                (11., 11.),
                (16.5, 11.),
                (16.5, 16.5),
                (11., 16.5),
                (11., 11.),
            ],
        ],
        Icon::Settings => vec![
            vec![(10., 3.), (10., 5.5)],
            vec![(10., 14.5), (10., 17.)],
            vec![(3., 10.), (5.5, 10.)],
            vec![(14.5, 10.), (17., 10.)],
            vec![(5., 5.), (6.8, 6.8)],
            vec![(13.2, 13.2), (15., 15.)],
            vec![(15., 5.), (13.2, 6.8)],
            vec![(6.8, 13.2), (5., 15.)],
        ],
        Icon::Refresh => vec![
            vec![(16.5, 7.), (16.5, 3.5), (13., 3.5)],
            vec![
                (16.5, 7.),
                (13.5, 4.5),
                (10., 3.5),
                (6., 5.),
                (4., 8.),
                (4.5, 12.),
                (7., 15.5),
                (11., 16.5),
                (14.5, 15.),
                (16.5, 12.),
            ],
        ],
        Icon::Search => vec![vec![(14.5, 14.5), (17.5, 17.5)]],
        Icon::Play => vec![vec![(7., 4.5), (16., 10.), (7., 15.5), (7., 4.5)]],
        Icon::External => vec![
            vec![(8., 4.), (4., 4.), (4., 16.), (16., 16.), (16., 12.)],
            vec![(11., 4.), (16., 4.), (16., 9.)],
            vec![(16., 4.), (10., 10.)],
        ],
        Icon::Globe => vec![
            vec![(3.5, 10.), (16.5, 10.)],
            vec![
                (10., 3.5),
                (7.5, 6.),
                (7.5, 14.),
                (10., 16.5),
                (12.5, 14.),
                (12.5, 6.),
                (10., 3.5),
            ],
        ],
        Icon::Pause => vec![vec![(6.5, 4.), (6.5, 16.)], vec![(13.5, 4.), (13.5, 16.)]],
        Icon::Close => vec![vec![(5., 5.), (15., 15.)], vec![(15., 5.), (5., 15.)]],
        Icon::Folder => vec![vec![
            (3., 5.),
            (8., 5.),
            (10., 7.5),
            (17., 7.5),
            (17., 16.),
            (3., 16.),
            (3., 5.),
        ]],
        Icon::Trash => vec![
            vec![(4., 5.5), (16., 5.5)],
            vec![(8., 5.5), (8., 3.5), (12., 3.5), (12., 5.5)],
            vec![(5.5, 5.5), (6.5, 16.5), (13.5, 16.5), (14.5, 5.5)],
            vec![(10., 8.5), (10., 13.5)],
        ],
        Icon::List => vec![
            vec![(7., 5.), (17., 5.)],
            vec![(7., 10.), (17., 10.)],
            vec![(7., 15.), (17., 15.)],
            vec![(3.5, 5.), (3.6, 5.)],
            vec![(3.5, 10.), (3.6, 10.)],
            vec![(3.5, 15.), (3.6, 15.)],
        ],
        Icon::Check => vec![vec![(4.5, 10.5), (8.5, 14.5), (16., 6.)]],
        Icon::WindowMinimize => vec![vec![(4.5, 10.5), (15.5, 10.5)]],
        Icon::WindowMaximize => vec![vec![(5., 5.), (15., 5.), (15., 15.), (5., 15.), (5., 5.)]],
        Icon::WindowRestore => vec![
            vec![
                (4.5, 7.5),
                (12.5, 7.5),
                (12.5, 15.5),
                (4.5, 15.5),
                (4.5, 7.5),
            ],
            vec![
                (7.5, 7.5),
                (7.5, 4.5),
                (15.5, 4.5),
                (15.5, 12.5),
                (12.5, 12.5),
            ],
        ],
        Icon::WindowClose => vec![vec![(5., 5.), (15., 15.)], vec![(15., 5.), (5., 15.)]],
        Icon::Palette => vec![vec![(12.5, 13.2), (14.2, 14.5)]],
        Icon::Plus => vec![vec![(5.5, 10.), (14.5, 10.)], vec![(10., 5.5), (10., 14.5)]],
        Icon::ChevronDown => vec![vec![(5.5, 8.), (10., 12.5), (14.5, 8.)]],
        Icon::ChevronRight => vec![vec![(8., 5.5), (12.5, 10.), (8., 14.5)]],
    }
}

fn circles(icon: Icon) -> Vec<(f32, f32, f32)> {
    match icon {
        Icon::Settings => vec![(10., 10., 3.2)],
        Icon::Search => vec![(9., 9., 5.5)],
        Icon::Globe => vec![(10., 10., 6.5)],
        Icon::Palette => vec![
            (10., 10., 6.8),
            (7.3, 8.2, 1.0),
            (10.5, 6.8, 1.0),
            (13.2, 9.5, 1.0),
            (7.8, 12.2, 1.0),
        ],
        _ => Vec::new(),
    }
}

/// Render `icon` at `size` px in `color`, stroke width scaled to
/// the 20-unit design grid.
pub fn icon(icon: Icon, size: f32, color: Rgba) -> impl gpui::IntoElement {
    let stroke_units = match icon {
        Icon::WindowMinimize | Icon::WindowMaximize | Icon::WindowRestore | Icon::WindowClose => {
            1.4
        }
        _ => 1.8,
    };
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let scale = size / 20.0;
            let origin = bounds.origin;
            let to_point = |(x, y): Pt| point(origin.x + px(x * scale), origin.y + px(y * scale));
            let mut builder = PathBuilder::stroke(px(stroke_units * scale));
            for line in lines(icon) {
                for (index, pt) in line.into_iter().enumerate() {
                    if index == 0 {
                        builder.move_to(to_point(pt));
                    } else {
                        builder.line_to(to_point(pt));
                    }
                }
            }
            for (cx, cy, r) in circles(icon) {
                let steps = 24;
                for step in 0..=steps {
                    let angle = step as f32 / steps as f32 * std::f32::consts::TAU;
                    let pt = (cx + r * angle.cos(), cy + r * angle.sin());
                    if step == 0 {
                        builder.move_to(to_point(pt));
                    } else {
                        builder.line_to(to_point(pt));
                    }
                }
            }
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        },
    )
    .w(px(size))
    .h(px(size))
    .flex_none()
}
