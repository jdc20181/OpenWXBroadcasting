//! Graphics themes (CWXB-236): one switch that restyles every graphic at render time.
//!
//! A theme is a small set of named tokens: colours, fonts, panel style, background, frame look,
//! icon and motion choices. Graphics never store resolved theme colours. The renderer resolves
//! them when it draws, the same way `$primary` already works, so saved graphics, catalog renders
//! and exports all follow a theme switch. Data colours (legends, NWS / SPC hazard colours, radar
//! palettes) are never tokens and never change.
//!
//! Resolution order for a colour or font: the graphic's own explicit value, then the theme, then
//! the station brand kit, then the built-in default. A theme colour left empty keeps the
//! station's brand colour (Classic and Modern leave them all empty). The station's fonts win over
//! a theme's fonts unless "use theme fonts" is switched on.
//!
//! Themes are JSON files in the media library's `themes` folder (shareable: copy the file to
//! another station). Twelve are built in (`builtin`). The picker with their pictures is
//! ui/theme_browser.rs; after changing a built-in theme, redraw the pictures (see there).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use super::model::{Fill, GraphicDoc, StrokeStyle};
use crate::config::Brand;

/// How the shared content panels are drawn.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum PanelStyle {
    /// Opaque panel in the theme's panel colour.
    #[default]
    Solid,
    /// Translucent fill with a light edge highlight (no real backdrop blur: free on 4K).
    Glass,
    /// Faint fill with an accent-coloured outline.
    Outline,
    /// See-through sheet with no edge (the Classic look's panels).
    Flat,
}

impl PanelStyle {
    pub const ALL: [PanelStyle; 4] = [PanelStyle::Solid, PanelStyle::Glass, PanelStyle::Outline, PanelStyle::Flat];

    pub fn label(self) -> &'static str {
        match self {
            PanelStyle::Solid => "Solid",
            PanelStyle::Glass => "Glass",
            PanelStyle::Outline => "Outline",
            PanelStyle::Flat => "Flat",
        }
    }
}

/// What fills a full-screen graphic's background when it uses the theme background.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum BackgroundKind {
    /// The theme's two-colour gradient.
    #[default]
    Gradient,
    /// The generated sky picture for the current weather (`{{sky_image}}`).
    Sky,
    /// A season picture from the media library's `themes/seasons/<season>/` folder; the gradient
    /// when no image pack is installed.
    SeasonImage,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ThemeColors {
    pub primary: Option<String>,
    pub secondary: Option<String>,
    pub panel: Option<String>,
    pub panel_edge: Option<String>,
    pub text: Option<String>,
    pub muted: Option<String>,
    pub alert: Option<String>,
    pub warning: Option<String>,
    /// The modern header plate's gradient and the ink on it.
    pub header_from: Option<String>,
    pub header_to: Option<String>,
    pub header_ink: Option<String>,
    /// The bar under the header (modern look) and the footer band.
    pub accent_bar_from: Option<String>,
    pub accent_bar_to: Option<String>,
    /// Text on the accent bar (the modern subtitle line).
    pub accent_bar_ink: Option<String>,
    pub footer_from: Option<String>,
    pub footer_to: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ThemeFonts {
    pub display: Option<String>,
    pub body: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ThemePanel {
    pub style: PanelStyle,
    /// Corner radius; None keeps each panel's own.
    pub radius: Option<f32>,
    /// Fill opacity for Solid and Glass panels.
    pub opacity: f32,
}

impl Default for ThemePanel {
    fn default() -> Self {
        Self { style: PanelStyle::Solid, radius: None, opacity: 0.92 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ThemeBackground {
    pub kind: BackgroundKind,
    pub from: String,
    pub to: String,
    pub angle: f32,
    /// Darkening over a picture background so text stays readable (0 = none, 1 = black).
    pub dim: f32,
}

impl Default for ThemeBackground {
    fn default() -> Self {
        Self { kind: BackgroundKind::Gradient, from: "#050E1C".into(), to: "#12305A".into(), angle: 155.0, dim: 0.45 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ThemeIcons {
    /// "meteocons-fill", "meteocons-line" or "flat".
    pub set: String,
    pub tint: Option<String>,
}

impl Default for ThemeIcons {
    fn default() -> Self {
        Self { set: "meteocons-fill".into(), tint: None }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ThemeMotion {
    /// "rise", "slide" or "fade".
    pub entrance: String,
    pub speed: f32,
}

impl Default for ThemeMotion {
    fn default() -> Self {
        Self { entrance: "rise".into(), speed: 1.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Theme {
    pub id: String,
    pub name: String,
    /// "winter", "spring", "summer", "fall" (season pictures and seasonal themes).
    pub season: Option<String>,
    pub colors: ThemeColors,
    pub fonts: ThemeFonts,
    pub panel: ThemePanel,
    /// The frame look ("classic" or "modern", see look.rs).
    pub frame: String,
    pub background: ThemeBackground,
    pub icons: ThemeIcons,
    pub motion: ThemeMotion,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            id: "modern".into(),
            name: "Modern".into(),
            season: None,
            colors: ThemeColors::default(),
            fonts: ThemeFonts::default(),
            panel: ThemePanel { style: PanelStyle::Glass, ..ThemePanel::default() },
            frame: "modern".into(),
            background: ThemeBackground::default(),
            icons: ThemeIcons::default(),
            motion: ThemeMotion::default(),
        }
    }
}

fn some(v: &str) -> Option<String> {
    Some(v.to_string())
}

impl Theme {
    /// This brand with the theme's colours (and fonts, when `theme_fonts`), keeping the
    /// station's logos, brand kit and name. Colours the theme leaves empty stay the station's.
    pub fn brand(&self, base: &Brand, theme_fonts: bool) -> Brand {
        let pick = |theme: &Option<String>, own: &String| theme.clone().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| own.clone());
        let mut b = base.clone();
        b.primary = pick(&self.colors.primary, &base.primary);
        b.secondary = pick(&self.colors.secondary, &base.secondary);
        b.panel = pick(&self.colors.panel, &base.panel);
        b.text = pick(&self.colors.text, &base.text);
        b.muted = pick(&self.colors.muted, &base.muted);
        b.alert = pick(&self.colors.alert, &base.alert);
        b.warning = pick(&self.colors.warning, &base.warning);
        if theme_fonts {
            b.font_display = pick(&self.fonts.display, &base.font_display);
            b.font_body = pick(&self.fonts.body, &base.font_body);
        }
        b
    }

    /// The value of a `$theme.<name>` token, when this theme sets it.
    pub fn token(&self, name: &str) -> Option<&str> {
        let c = &self.colors;
        let v = match name {
            "primary" => &c.primary,
            "secondary" => &c.secondary,
            "panel" => &c.panel,
            "panel_edge" => &c.panel_edge,
            "text" => &c.text,
            "muted" => &c.muted,
            "alert" => &c.alert,
            "warning" => &c.warning,
            "header_from" => &c.header_from,
            "header_to" => &c.header_to,
            "header_ink" => &c.header_ink,
            "accent_bar_from" => &c.accent_bar_from,
            "accent_bar_to" => &c.accent_bar_to,
            "accent_bar_ink" => &c.accent_bar_ink,
            "footer_from" => &c.footer_from,
            "footer_to" => &c.footer_to,
            "bg_from" => return Some(self.background.from.as_str()),
            "bg_to" => return Some(self.background.to.as_str()),
            _ => return None,
        };
        v.as_deref().filter(|v| !v.trim().is_empty())
    }

    /// The theme's background as a gradient fill.
    pub fn background_fill(&self) -> Fill {
        Fill::linear(&self.background.from, &self.background.to, self.background.angle)
    }

    /// A shared content panel (`templates::panel()`, the looks' stock panels or `$panelbox`)
    /// restyled in this theme's panel style, as (fill, outline, radius). None when the panel
    /// is already in the style its frame look draws natively (so nothing changes until a theme
    /// with a different panel style is picked) or when `fill` is not a stock panel.
    pub fn panel_override(&self, fill: &Fill, look: &str, brand: &Brand) -> Option<(Fill, Option<StrokeStyle>, Option<f32>)> {
        if !is_stock_panel(fill) {
            return None;
        }
        let native = if super::look::normalize(look) == "classic" { PanelStyle::Flat } else { PanelStyle::Glass };
        let token_panel = matches!(fill, Fill::Solid { color } if color == PANEL_TOKEN);
        // A theme with a panel colour of its own (Winter, Glass) draws it even in the same style.
        if self.panel.style == native && !token_panel && self.token("panel").is_none() {
            return None;
        }
        let panel = super::parse_color(&brand.panel, brand);
        let secondary = super::parse_color(&brand.secondary, brand);
        let rgba = |c: tiny_skia::Color, a: f32| {
            let c = c.to_color_u8();
            format!("rgba({},{},{},{:.2})", c.red(), c.green(), c.blue(), a.clamp(0.0, 1.0))
        };
        let edge = self.token("panel_edge").map(str::to_string);
        let out = match self.panel.style {
            PanelStyle::Solid => (Fill::solid(&rgba(panel, self.panel.opacity)), edge.map(|color| StrokeStyle { color, width: 2.0 })),
            PanelStyle::Glass => (
                Fill::linear(&rgba(panel, self.panel.opacity * 0.72), &rgba(secondary, self.panel.opacity * 0.6), 90.0),
                Some(StrokeStyle { color: edge.unwrap_or_else(|| "rgba(255,255,255,0.22)".into()), width: 2.0 }),
            ),
            PanelStyle::Outline => (
                Fill::solid(&rgba(panel, 0.22)),
                Some(StrokeStyle { color: edge.unwrap_or_else(|| "$primary".into()), width: 3.0 }),
            ),
            PanelStyle::Flat => (Fill::solid(&rgba(panel, 1.0)), None),
        };
        Some((out.0, out.1, self.panel.radius))
    }
}

/// Fill a template can use for "a content panel in the theme's style".
pub const PANEL_TOKEN: &str = "$panelbox";

/// The content-panel fills the built-in frames use (classic sheet, modern glass gradient).
pub fn is_stock_panel(fill: &Fill) -> bool {
    match fill {
        Fill::Solid { color } => color == PANEL_TOKEN || color.replace(' ', "") == super::look::CLASSIC_PANEL,
        Fill::Linear { from, to, .. } => from == super::look::MODERN_PANEL_FROM && to == super::look::MODERN_PANEL_TO,
        Fill::Theme => false,
    }
}

/// The stock frame backgrounds (classic and modern gradients, and the first severe graphics'
/// own ones), which a theme replaces with its own background.
pub fn is_stock_background(fill: &Fill) -> bool {
    match fill {
        Fill::Linear { from, to, .. } => {
            (from == super::look::CLASSIC_BG.0 && to == super::look::CLASSIC_BG.1)
                || (from == super::look::MODERN_BG.0 && to == super::look::MODERN_BG.1)
                || ["#1A0B10", "#0B0F19", "#0E1A2C", "#07140C"].contains(&from.as_str())
        }
        Fill::Theme => true,
        Fill::Solid { .. } => false,
    }
}

// ---- Starter themes ----------------------------------------------------------------------------

/// The built-in themes, in picker order.
pub fn builtin() -> Vec<Theme> {
    let classic = Theme {
        id: "classic".into(),
        name: "Classic".into(),
        panel: ThemePanel { style: PanelStyle::Flat, ..ThemePanel::default() },
        frame: "classic".into(),
        background: ThemeBackground { from: super::look::CLASSIC_BG.0.into(), to: super::look::CLASSIC_BG.1.into(), angle: super::look::CLASSIC_BG.2, ..ThemeBackground::default() },
        motion: ThemeMotion { entrance: "slide".into(), speed: 1.0 },
        ..Theme::default()
    };
    let modern = Theme::default();
    let light = Theme {
        id: "light".into(),
        name: "Light".into(),
        colors: ThemeColors {
            primary: some("#0B6FB8"),
            secondary: some("#C5D4E5"),
            // Pale blue-grey, not white, so white weather-icon clouds still show.
            panel: some("#DCE6F1"),
            panel_edge: some("#9FB6CF"),
            text: some("#0E1A2B"),
            muted: some("#40526A"),
            alert: some("#C62828"),
            warning: some("#9A5B00"),
            header_from: some("#0B3A66"),
            header_to: some("#0B6FB8"),
            header_ink: some("#FFFFFF"),
            accent_bar_from: some("#FFFFFF"),
            accent_bar_to: some("#E3ECF6"),
            accent_bar_ink: some("#0B3A66"),
            footer_from: some("#0B3A66"),
            footer_to: some("#0E4C80"),
        },
        panel: ThemePanel { style: PanelStyle::Solid, opacity: 0.96, ..ThemePanel::default() },
        background: ThemeBackground { from: "#EEF4FA".into(), to: "#C6D8EA".into(), angle: 160.0, ..ThemeBackground::default() },
        icons: ThemeIcons { set: "meteocons-fill".into(), tint: None },
        ..Theme::default()
    };
    let high_contrast = Theme {
        id: "high_contrast".into(),
        name: "High contrast".into(),
        colors: ThemeColors {
            primary: some("#FFD400"),
            secondary: some("#000000"),
            panel: some("#000000"),
            panel_edge: some("#FFFFFF"),
            text: some("#FFFFFF"),
            muted: some("#E6E6E6"),
            alert: some("#FF453A"),
            warning: some("#FFB000"),
            header_from: some("#FFD400"),
            header_to: some("#FFD400"),
            header_ink: some("#000000"),
            accent_bar_from: some("#000000"),
            accent_bar_to: some("#000000"),
            accent_bar_ink: some("#FFD400"),
            footer_from: some("#000000"),
            footer_to: some("#000000"),
        },
        panel: ThemePanel { style: PanelStyle::Solid, opacity: 1.0, ..ThemePanel::default() },
        background: ThemeBackground { from: "#000000".into(), to: "#141414".into(), angle: 180.0, ..ThemeBackground::default() },
        ..Theme::default()
    };
    let winter = Theme {
        id: "winter".into(),
        name: "Winter".into(),
        season: some("winter"),
        colors: ThemeColors {
            primary: some("#8FD3FF"),
            secondary: some("#1B3354"),
            panel: some("#10223C"),
            panel_edge: some("rgba(190,228,255,0.35)"),
            text: some("#F4F8FF"),
            muted: some("#B4C6DE"),
            header_from: some("#F4FAFF"),
            header_to: some("#CFE6FA"),
            header_ink: some("#0B2240"),
            accent_bar_from: some("#123A66"),
            accent_bar_to: some("#2C6AA8"),
            footer_from: some("#071426"),
            footer_to: some("#123058"),
            ..ThemeColors::default()
        },
        panel: ThemePanel { style: PanelStyle::Glass, ..ThemePanel::default() },
        background: ThemeBackground { kind: BackgroundKind::SeasonImage, from: "#0A1A33".into(), to: "#3A5E8C".into(), angle: 150.0, dim: 0.5 },
        ..Theme::default()
    };
    let severe = Theme {
        id: "severe".into(),
        name: "Severe".into(),
        colors: ThemeColors {
            primary: some("#FF6A3D"),
            secondary: some("#3A1016"),
            panel: some("#1C0A0E"),
            panel_edge: some("rgba(255,120,90,0.45)"),
            text: some("#FFF6F3"),
            muted: some("#E2B6AC"),
            alert: some("#FF3B30"),
            warning: some("#FFB020"),
            header_from: some("#FFFFFF"),
            header_to: some("#F4E4E0"),
            header_ink: some("#3A0A10"),
            accent_bar_from: some("#7A0E18"),
            accent_bar_to: some("#B3121F"),
            footer_from: some("#14060A"),
            footer_to: some("#3A0F14"),
            ..ThemeColors::default()
        },
        panel: ThemePanel { style: PanelStyle::Solid, opacity: 0.9, ..ThemePanel::default() },
        background: ThemeBackground { from: "#12060A".into(), to: "#3D1015".into(), angle: 140.0, ..ThemeBackground::default() },
        ..Theme::default()
    };
    let minimal = Theme {
        id: "minimal".into(),
        name: "Minimal".into(),
        colors: ThemeColors {
            primary: some("#8AB4F8"),
            secondary: some("#2A2E35"),
            panel: some("#1D2025"),
            panel_edge: some("rgba(255,255,255,0.20)"),
            text: some("#FFFFFF"),
            muted: some("#B3BAC5"),
            header_from: some("#17191D"),
            header_to: some("#17191D"),
            header_ink: some("#FFFFFF"),
            accent_bar_from: some("#8AB4F8"),
            accent_bar_to: some("#8AB4F8"),
            accent_bar_ink: some("#10141A"),
            footer_from: some("#17191D"),
            footer_to: some("#17191D"),
            ..ThemeColors::default()
        },
        panel: ThemePanel { style: PanelStyle::Outline, radius: Some(4.0), ..ThemePanel::default() },
        background: ThemeBackground { from: "#17191D".into(), to: "#1F2228".into(), angle: 180.0, ..ThemeBackground::default() },
        ..Theme::default()
    };
    let glass = Theme {
        id: "glass".into(),
        name: "Glass".into(),
        colors: ThemeColors {
            primary: some("#7DF3E1"),
            secondary: some("#5A62C8"),
            panel: some("#3B3680"),
            panel_edge: some("rgba(255,255,255,0.48)"),
            text: some("#FFFFFF"),
            muted: some("#D5D3F2"),
            header_from: some("#5B3FC4"),
            header_to: some("#1B7F9A"),
            header_ink: some("#FFFFFF"),
            accent_bar_from: some("#2B2566"),
            accent_bar_to: some("#1C4F78"),
            footer_from: some("#171236"),
            footer_to: some("#123F58"),
            ..ThemeColors::default()
        },
        panel: ThemePanel { style: PanelStyle::Glass, radius: Some(30.0), opacity: 0.62 },
        background: ThemeBackground { from: "#24175C".into(), to: "#0E6382".into(), angle: 135.0, ..ThemeBackground::default() },
        ..Theme::default()
    };
    let spring = Theme {
        id: "spring".into(),
        name: "Spring".into(),
        season: some("spring"),
        colors: ThemeColors {
            primary: some("#C6F08A"),
            secondary: some("#2A6B4A"),
            panel: some("#0F3A2A"),
            panel_edge: some("rgba(214,255,190,0.35)"),
            text: some("#F6FFF5"),
            muted: some("#C6E2CC"),
            header_from: some("#F8FFF2"),
            header_to: some("#D3F0BE"),
            header_ink: some("#12402C"),
            accent_bar_from: some("#B03A6B"),
            accent_bar_to: some("#C9527F"),
            footer_from: some("#0A2A20"),
            footer_to: some("#17523C"),
            ..ThemeColors::default()
        },
        background: ThemeBackground { from: "#0E3F30".into(), to: "#3F8560".into(), angle: 150.0, ..ThemeBackground::default() },
        ..Theme::default()
    };
    let summer = Theme {
        id: "summer".into(),
        name: "Summer".into(),
        season: some("summer"),
        colors: ThemeColors {
            primary: some("#FFD54A"),
            secondary: some("#0F5F8C"),
            panel: some("#083A5A"),
            panel_edge: some("rgba(255,225,130,0.40)"),
            text: some("#FFFFFF"),
            muted: some("#C6E1F0"),
            header_from: some("#FFF3C4"),
            header_to: some("#FFCF5C"),
            header_ink: some("#4A2400"),
            accent_bar_from: some("#B8430D"),
            accent_bar_to: some("#D2601A"),
            footer_from: some("#062B44"),
            footer_to: some("#0B4D74"),
            ..ThemeColors::default()
        },
        panel: ThemePanel { style: PanelStyle::Solid, opacity: 0.88, ..ThemePanel::default() },
        background: ThemeBackground { from: "#0A4A76".into(), to: "#1E86B4".into(), angle: 170.0, ..ThemeBackground::default() },
        ..Theme::default()
    };
    let fall = Theme {
        id: "fall".into(),
        name: "Fall".into(),
        season: some("fall"),
        colors: ThemeColors {
            primary: some("#FFB547"),
            secondary: some("#5A2A12"),
            panel: some("#2E170C"),
            panel_edge: some("rgba(255,190,110,0.38)"),
            text: some("#FFF8EE"),
            muted: some("#E6CBAE"),
            header_from: some("#FFF2DE"),
            header_to: some("#F0C78C"),
            header_ink: some("#4A1E06"),
            accent_bar_from: some("#8A2F10"),
            accent_bar_to: some("#B5501C"),
            footer_from: some("#1B0D06"),
            footer_to: some("#4A220D"),
            ..ThemeColors::default()
        },
        panel: ThemePanel { style: PanelStyle::Solid, opacity: 0.88, ..ThemePanel::default() },
        background: ThemeBackground { from: "#2A140A".into(), to: "#7A3D17".into(), angle: 145.0, ..ThemeBackground::default() },
        ..Theme::default()
    };
    let tropical = Theme {
        id: "tropical".into(),
        name: "Tropical".into(),
        colors: ThemeColors {
            primary: some("#FFA27F"),
            secondary: some("#0C6570"),
            panel: some("#05343E"),
            panel_edge: some("rgba(160,245,235,0.38)"),
            text: some("#F3FFFD"),
            muted: some("#B9DDDD"),
            header_from: some("#EBFFFB"),
            header_to: some("#A9EDE2"),
            header_ink: some("#043B42"),
            accent_bar_from: some("#B8432B"),
            accent_bar_to: some("#CF5F43"),
            footer_from: some("#04242C"),
            footer_to: some("#0A4D58"),
            ..ThemeColors::default()
        },
        background: ThemeBackground { from: "#063440".into(), to: "#0E7F89".into(), angle: 160.0, ..ThemeBackground::default() },
        ..Theme::default()
    };
    vec![classic, modern, light, high_contrast, winter, severe, minimal, glass, spring, summer, fall, tropical]
}

/// Themes saved as JSON in `dir` (the media library's `themes` folder). Bad files are skipped
/// with a warning; a file's id defaults to its file name.
pub fn load_dir(dir: &Path) -> Vec<Theme> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("json")) != Some(true) {
            continue;
        }
        match std::fs::read_to_string(&path).map_err(anyhow::Error::from).and_then(|s| Ok(serde_json::from_str::<Theme>(&s)?)) {
            Ok(mut theme) => {
                if theme.id.trim().is_empty() {
                    theme.id = path.file_stem().and_then(|s| s.to_str()).unwrap_or("theme").to_string();
                }
                if theme.name.trim().is_empty() {
                    theme.name = theme.id.clone();
                }
                out.push(theme);
            }
            Err(e) => log::warn!("theme {}: {e}", path.display()),
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// The media library's themes folder.
pub fn themes_dir() -> PathBuf {
    crate::config::LibraryPaths::get().media.join("themes")
}

/// Save a theme as a shareable JSON file in the themes folder; returns the path.
pub fn save(theme: &Theme) -> anyhow::Result<PathBuf> {
    let dir = themes_dir();
    std::fs::create_dir_all(&dir)?;
    let clean: String = theme.id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    let path = dir.join(format!("{clean}.json"));
    std::fs::write(&path, serde_json::to_string_pretty(theme)?)?;
    Ok(path)
}

/// Every theme to offer: the built-in ones, then the library's files (a file with a built-in id
/// replaces that built-in).
pub fn all() -> Vec<Theme> {
    let mut out = builtin();
    for theme in load_dir(&themes_dir()) {
        match out.iter_mut().find(|t| t.id == theme.id) {
            Some(slot) => *slot = theme,
            None => out.push(theme),
        }
    }
    out
}

// ---- The active theme --------------------------------------------------------------------------

/// The theme graphics render in.
#[derive(Clone, Debug)]
pub struct Active {
    pub theme: Theme,
    /// A theme was picked in Settings (not just the Look): its frame and background are applied
    /// to every graphic at render time. False keeps graphics exactly as they were built.
    pub explicit: bool,
    /// "Use theme fonts" is on.
    pub fonts: bool,
}

fn active_slot() -> &'static RwLock<Arc<Active>> {
    static A: OnceLock<RwLock<Arc<Active>>> = OnceLock::new();
    A.get_or_init(|| RwLock::new(Arc::new(Active { theme: Theme::default(), explicit: false, fonts: false })))
}

thread_local! {
    /// Per-thread override (tests and contact sheets render several themes side by side).
    static OVERRIDE: RefCell<Option<Arc<Active>>> = const { RefCell::new(None) };
}

/// Pick the active theme from the settings: `theme_id` ("" follows the Look, `look`), and
/// whether theme fonts win over the station's.
pub fn set_active(theme_id: &str, theme_fonts: bool, look: &str) {
    let explicit = !theme_id.trim().is_empty();
    let id = if explicit { theme_id.trim().to_string() } else { super::look::normalize(look).to_string() };
    let theme = all().into_iter().find(|t| t.id == id).unwrap_or_else(|| {
        builtin().into_iter().find(|t| t.id == super::look::normalize(look)).unwrap_or_default()
    });
    if explicit {
        super::look::set_default(&theme.frame);
    }
    if let Ok(mut slot) = active_slot().write() {
        *slot = Arc::new(Active { theme, explicit, fonts: theme_fonts });
    }
}

/// The theme graphics render in on this thread.
pub fn active() -> Arc<Active> {
    if let Some(a) = OVERRIDE.with(|o| o.borrow().clone()) {
        return a;
    }
    active_slot().read().map(|a| a.clone()).unwrap_or_else(|_| Arc::new(Active { theme: Theme::default(), explicit: false, fonts: false }))
}

/// Render with `theme` on this thread until the guard drops (tests, contact sheets, previews).
pub fn scoped(theme: Theme, theme_fonts: bool) -> ScopedTheme {
    let prev = OVERRIDE.with(|o| o.borrow_mut().replace(Arc::new(Active { theme, explicit: true, fonts: theme_fonts })));
    ScopedTheme { prev }
}

pub struct ScopedTheme {
    prev: Option<Arc<Active>>,
}

impl Drop for ScopedTheme {
    fn drop(&mut self) {
        let prev = self.prev.take();
        OVERRIDE.with(|o| *o.borrow_mut() = prev);
    }
}

fn blend(under: tiny_skia::Color, over: tiny_skia::Color) -> tiny_skia::Color {
    let a = over.alpha();
    tiny_skia::Color::from_rgba(
        over.red() * a + under.red() * (1.0 - a),
        over.green() * a + under.green() * (1.0 - a),
        over.blue() * a + under.blue() * (1.0 - a),
        1.0,
    )
    .unwrap_or(under)
}

/// The colour a fill reads as (a gradient as its middle).
pub(crate) fn fill_color(fill: &Fill, brand: &Brand, theme: &Theme) -> tiny_skia::Color {
    let half = |c: tiny_skia::Color| tiny_skia::Color::from_rgba(c.red(), c.green(), c.blue(), c.alpha() * 0.5).unwrap_or(c);
    match fill {
        Fill::Solid { color } => super::parse_color(color, brand),
        Fill::Linear { from, to, .. } => blend(super::parse_color(from, brand), half(super::parse_color(to, brand))),
        Fill::Theme => blend(super::parse_color(&theme.background.from, brand), half(super::parse_color(&theme.background.to, brand))),
    }
}

/// What lies under the centre of layer `i`: the background with every visible shape that covers
/// that point blended on in layer order (theme panel styles applied). None when a picture
/// covers it (its colours can't be judged).
pub(crate) fn under_color(doc: &GraphicDoc, i: usize, theme: &Theme, brand: &Brand) -> Option<tiny_skia::Color> {
    use super::model::LayerKind;
    let layer = &doc.layers[i];
    let (cx, cy) = (layer.x + layer.w / 2.0, layer.y + layer.h / 2.0);
    let mut under = fill_color(doc.background.as_ref()?, brand, theme);
    for shape in doc.layers[..i].iter().filter(|l| l.visible && l.opacity > 0.05) {
        if cx < shape.x || cy < shape.y || cx > shape.x + shape.w || cy > shape.y + shape.h {
            continue;
        }
        let fill = match &shape.kind {
            LayerKind::Rect { fill, .. } => theme.panel_override(fill, &doc.look, brand).map(|(f, _, _)| f).unwrap_or_else(|| fill.clone()),
            LayerKind::Ellipse { fill, .. } => fill.clone(),
            LayerKind::Image { .. } | LayerKind::RiskMap { .. } | LayerKind::Chart { .. } => return None,
            _ => continue,
        };
        let c = fill_color(&fill, brand, theme);
        under = blend(under, tiny_skia::Color::from_rgba(c.red(), c.green(), c.blue(), c.alpha() * shape.opacity).unwrap_or(c));
    }
    Some(under)
}

fn hex(c: tiny_skia::Color) -> String {
    let c = c.to_color_u8();
    format!("#{:02X}{:02X}{:02X}", c.red(), c.green(), c.blue())
}

/// The least contrast text may have in a theme: a little over the 3:1 large-text level, which
/// left the Light theme's amber dim on the dark red alert graphic.
const MIN_INK: f32 = 3.5;

/// Text that a theme would leave hard to read (light text on a light theme's white panels, for
/// example) switches to black or white, whichever reads on what's under it. Data colours on
/// shapes are not touched; only the ink of text that reads worse than `MIN_INK` changes.
fn fix_ink(doc: &mut GraphicDoc, theme: &Theme, brand: &Brand) -> bool {
    use super::model::LayerKind;
    let mut changed = false;
    for i in 0..doc.layers.len() {
        let (color, visible) = match &doc.layers[i].kind {
            LayerKind::Text { color, .. } => (color.clone(), doc.layers[i].visible),
            _ => continue,
        };
        if !visible || color.contains("{{") {
            continue;
        }
        // A drop shadow behind dark ink smudges it (light themes): drop the shadow.
        let ink_now = super::parse_color(&color, brand);
        if crate::map::layers::contrast(ink_now, tiny_skia::Color::BLACK) < 3.0 {
            if let LayerKind::Text { shadow, .. } = &mut doc.layers[i].kind {
                if *shadow {
                    *shadow = false;
                    changed = true;
                }
            }
        }
        let Some(under) = under_color(doc, i, theme, brand) else { continue };
        let ink = super::parse_color(&color, brand);
        if crate::map::layers::contrast(ink, under) >= MIN_INK {
            continue;
        }
        let better = hex(crate::map::layers::ink_on(under));
        let dark_ink = crate::map::layers::contrast(crate::map::layers::ink_on(under), tiny_skia::Color::BLACK) < 3.0;
        if let LayerKind::Text { color, shadow, .. } = &mut doc.layers[i].kind {
            *color = better;
            if dark_ink {
                *shadow = false;
            }
            changed = true;
        }
    }
    changed
}

/// `doc` as the active theme draws it, when that differs: the theme's frame look, the theme
/// background in place of a stock gradient, and readable ink. None when nothing changes (no
/// theme picked, or nothing to change).
pub fn restyle(doc: &GraphicDoc, active: &Active, brand: &Brand) -> Option<GraphicDoc> {
    if !active.explicit {
        return None;
    }
    let frame = super::look::normalize(&active.theme.frame);
    // Graphics with the standard frame are re-framed every time (look::apply is idempotent), so
    // a saved graphic picks up the theme's frame colours, not only a change of look.
    let framed = doc.layers.iter().any(|l| l.name == "Header" || l.name == "Footer");
    let rebg = doc.background.as_ref().is_some_and(|b| is_stock_background(b) && *b != Fill::Theme);
    let mut out = doc.clone();
    if framed {
        super::look::apply(&mut out, frame);
    }
    if rebg {
        out.background = Some(Fill::Theme);
    }
    let inked = out.background.is_some() && fix_ink(&mut out, &active.theme, brand);
    (framed || rebg || inked).then_some(out)
}

/// The season for a date (northern hemisphere: Dec-Feb winter...).
pub fn season_of(date: chrono::NaiveDate) -> &'static str {
    use chrono::Datelike;
    match date.month() {
        12 | 1 | 2 => "winter",
        3..=5 => "spring",
        6..=8 => "summer",
        _ => "fall",
    }
}

/// A season picture for the theme (its own season, else today's), picked by the day of the
/// year so it changes daily; None without an image pack in `<media>/themes/seasons/<season>/`.
/// Returned as a path relative to the media folder, for the renderer's media cache.
pub fn season_image(theme: &Theme, media_dir: &Path, today: chrono::NaiveDate) -> Option<String> {
    use chrono::Datelike;
    let season = theme.season.clone().unwrap_or_else(|| season_of(today).to_string());
    let dir = media_dir.join("themes").join("seasons").join(&season);
    let mut files: Vec<String> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let lower = name.to_lowercase();
            (lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg")).then_some(name)
        })
        .collect();
    if files.is_empty() {
        return None;
    }
    files.sort();
    let pick = &files[today.ordinal0() as usize % files.len()];
    Some(format!("themes/seasons/{season}/{pick}"))
}

#[cfg(test)]
mod tests;
