//! Every color, size, and font of the app. To change the look, change the values here.

use std::sync::Arc;

use eframe::egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Style,
    TextStyle, Visuals,
};

use crate::places;

pub const GROUND: Color32 = Color32::from_rgb(0xf6, 0xf2, 0xe9);
pub const TITLE_BAR: Color32 = Color32::from_rgb(0xed, 0xe7, 0xda);
pub const LINE: Color32 = Color32::from_rgb(0xcf, 0xc7, 0xb6);
pub const TEXT: Color32 = Color32::from_rgb(0x26, 0x23, 0x1d);
pub const QUIET_TEXT: Color32 = Color32::from_rgb(0x62, 0x5c, 0x50);
/// The main button and the levels.
pub const GREEN: Color32 = Color32::from_rgb(0x1e, 0x44, 0x38);
pub const GREEN_HOVER: Color32 = Color32::from_rgb(0x2b, 0x59, 0x4a);
pub const LEVEL_GROUND: Color32 = Color32::from_rgb(0xd9, 0xd2, 0xc3);
/// Recording, and anything that went wrong. Nothing else is red.
pub const RED: Color32 = Color32::from_rgb(0xa8, 0x2a, 0x20);
pub const RED_HOVER: Color32 = Color32::from_rgb(0xc0, 0x38, 0x2c);
pub const DISABLED: Color32 = Color32::from_rgb(0xb9, 0xb3, 0xa5);
pub const ON_COLOR: Color32 = Color32::from_rgb(0xf8, 0xf4, 0xea);

pub const WINDOW_WIDTH: f32 = 340.0;
pub const WINDOW_RADIUS: u8 = 8;
pub const STRIP_HEIGHT: f32 = 44.0;
pub const STRIP_RADIUS: u8 = 22;
pub const BUTTON_RADIUS: u8 = 5;
pub const MARGIN: i8 = 18;
pub const GAP: f32 = 13.0;
pub const TITLE_HEIGHT: f32 = 32.0;
pub const LEVEL_HEIGHT: f32 = 7.0;

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}

/// Only for the name of the app and for times.
pub fn serif(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SERIF.into()))
}

const BODY: &str = "body";
const BOLD: &str = "bold";
const SERIF: &str = "serif";

/// The first file that this PC has is used. egui itself brings no Japanese letters, and
/// every Windows PC has `msgothic.ttc`. Without a serif the body font takes its place.
const FONTS: [(&str, &[&str]); 3] = [
    (BODY, &["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"]),
    (BOLD, &["YuGothB.ttc", "meiryob.ttc", "msgothic.ttc"]),
    (
        SERIF,
        &["yumindb.ttf", "yumin.ttf", "msmincho.ttc", "cambria.ttc"],
    ),
];

pub struct Look {
    fonts: Option<FontDefinitions>,
}

impl Look {
    pub fn install(context: &Context) -> Self {
        let mut fonts = FontDefinitions::default();
        let latin = fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        let found: Vec<&str> = FONTS
            .iter()
            .filter_map(|(name, files)| {
                let data = files.iter().find_map(|file| places::font(file))?;
                let data = Arc::new(FontData::from_owned(data));
                fonts.font_data.insert((*name).to_owned(), data);
                Some(*name)
            })
            .collect();
        for (name, _) in FONTS {
            let mut list: Vec<String> = [name, BODY]
                .into_iter()
                .filter(|name| found.contains(name))
                .map(str::to_owned)
                .collect();
            list.extend(latin.iter().cloned());
            fonts.families.insert(family(name), list);
        }
        context.set_fonts(fonts.clone());
        context.all_styles_mut(style);
        Self { fonts: Some(fonts) }
    }

    /// Fonts disagree about where a line's middle is, and 游ゴシック sits visibly off it.
    /// This measures each font once, on the first frame, and moves it to the middle.
    pub fn center_fonts(&mut self, context: &Context) {
        let Some(mut fonts) = self.fonts.take() else {
            return;
        };
        for (name, sample) in [(BODY, "\u{56FD}"), (BOLD, "\u{56FD}"), (SERIF, "0")] {
            let galley = context.fonts_mut(|view| {
                view.layout_no_wrap(sample.into(), FontId::new(SAMPLE, family(name)), TEXT)
            });
            let off = galley.rect.center().y - galley.mesh_bounds.center().y;
            if let Some(data) = fonts.font_data.get_mut(name) {
                Arc::make_mut(data).tweak.y_offset_factor = off / SAMPLE;
            }
        }
        context.set_fonts(fonts);
    }
}

const SAMPLE: f32 = 64.0;

fn family(name: &str) -> FontFamily {
    if name == BODY {
        FontFamily::Proportional
    } else {
        FontFamily::Name(name.into())
    }
}

/// For the parts that egui draws itself: the list of microphones.
fn style(style: &mut Style) {
    style.visuals = Visuals::light();
    let visuals = &mut style.visuals;
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = GROUND;
    visuals.window_fill = GROUND;
    visuals.window_stroke = Stroke::new(1.0, LINE);
    visuals.selection.bg_fill = LEVEL_GROUND;
    visuals.selection.stroke = Stroke::new(1.0, TEXT);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
        &mut visuals.widgets.noninteractive,
    ] {
        widget.weak_bg_fill = GROUND;
        widget.bg_fill = GROUND;
        widget.bg_stroke = Stroke::new(1.0, LINE);
        widget.fg_stroke = Stroke::new(1.0, TEXT);
        widget.corner_radius = CornerRadius::same(BUTTON_RADIUS);
        widget.expansion = 0.0;
    }
    visuals.widgets.hovered.weak_bg_fill = TITLE_BAR;
    visuals.widgets.hovered.bg_fill = TITLE_BAR;
    style.spacing.interact_size.y = 28.0;
    let scroll = &mut style.spacing.scroll;
    scroll.bar_width = 8.0;
    scroll.interact_background_opacity = 0.0;
    scroll.interact_handle_opacity = 0.4;
    style.spacing.button_padding.x = 10.0;
    style.text_styles.insert(TextStyle::Body, body(13.0));
    style.text_styles.insert(TextStyle::Button, body(13.0));
}
