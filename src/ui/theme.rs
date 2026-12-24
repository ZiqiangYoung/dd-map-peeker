use ratatui::style::{Color, Modifier, Style};

use crate::game::catalog::CurioRisk;
use crate::game::model::{AlertSeverity, TorchBand};

/// Darkest Dungeon "Torchlight & Iron Crown" truecolor palette.
pub struct Theme;

impl Theme {
    pub const BG_VOID: Color = Color::Rgb(13, 12, 16);
    pub const BG_PANEL: Color = Color::Rgb(21, 19, 27);
    pub const BG_ELEVATED: Color = Color::Rgb(33, 29, 42);
    pub const BG_SELECT: Color = Color::Rgb(46, 40, 56);

    pub const BORDER_MUTED: Color = Color::Rgb(86, 74, 59);
    pub const BORDER_GOLD: Color = Color::Rgb(208, 166, 86);

    pub const PARCHMENT: Color = Color::Rgb(235, 225, 204);
    pub const MUTED: Color = Color::Rgb(142, 134, 152);
    pub const DIM: Color = Color::Rgb(78, 72, 88);

    pub const CRIMSON: Color = Color::Rgb(229, 82, 95);
    pub const CRIMSON_BG: Color = Color::Rgb(82, 24, 34);

    pub const GOLD: Color = Color::Rgb(246, 198, 84);
    pub const GOLD_BG: Color = Color::Rgb(74, 56, 18);

    pub const EMERALD: Color = Color::Rgb(82, 222, 146);
    pub const EMERALD_BRIGHT: Color = Color::Rgb(152, 255, 196);
    pub const EMERALD_BG: Color = Color::Rgb(18, 66, 44);

    pub const AMETHYST: Color = Color::Rgb(204, 128, 255);
    pub const AMETHYST_BG: Color = Color::Rgb(58, 26, 84);

    pub const CYAN: Color = Color::Rgb(112, 196, 232);
    pub const CYAN_BG: Color = Color::Rgb(22, 52, 68);

    pub const COBALT: Color = Color::Rgb(104, 164, 255);
    pub const AMBER: Color = Color::Rgb(242, 152, 66);
    pub const ROUTE_GOLD: Color = Color::Rgb(255, 214, 102);

    pub fn torch_color(band: TorchBand) -> Color {
        match band {
            TorchBand::Radiant => Self::GOLD,
            TorchBand::Dim => Self::AMBER,
            TorchBand::Shadowy => Color::Rgb(214, 102, 58),
            TorchBand::Darkness => Self::CRIMSON,
            TorchBand::PitchBlack => Self::AMETHYST,
        }
    }

    pub fn alert_color(sev: AlertSeverity) -> Color {
        match sev {
            AlertSeverity::Critical => Self::CRIMSON,
            AlertSeverity::Warning => Self::AMBER,
            AlertSeverity::Info => Self::AMETHYST,
        }
    }

    pub fn risk_color(risk: CurioRisk) -> Color {
        match risk {
            CurioRisk::Safe => Self::EMERALD,
            CurioRisk::Caution => Self::AMBER,
            CurioRisk::Danger => Self::CRIMSON,
            CurioRisk::Quest => Self::GOLD,
        }
    }

    pub fn title() -> Style {
        Style::default()
            .fg(Self::GOLD)
            .add_modifier(Modifier::BOLD)
    }

    pub fn text() -> Style {
        Style::default().fg(Self::PARCHMENT)
    }

    pub fn muted() -> Style {
        Style::default().fg(Self::MUTED)
    }
}

/// Guaranteed single-width terminal glyphs (Unicode crisp mode or pure ASCII mode).
#[derive(Debug, Clone, Copy)]
pub struct Glyphs {
    pub player: char,
    pub secret_room: char,
    pub secret_door: char,
    pub quest: char,
    pub battle: char,
    pub boss: char,
    pub trap: char,
    pub obstacle: char,
    pub hunger: char,
    pub curio: char,
    pub danger_curio: char,
    pub empty_h: char,
    pub empty_v: char,
    pub empty_dot: char,
    pub route_h: char,
    pub route_v: char,
    pub route_dot: char,
    pub crown: &'static str,
    pub ok: &'static str,
    pub missing: &'static str,
}

impl Glyphs {
    pub const fn unicode() -> Self {
        Self {
            player: '@',
            secret_room: '*',
            secret_door: '◈',
            quest: '★',
            battle: '!',
            boss: 'B',
            trap: '▲',
            obstacle: '▓',
            hunger: '♦',
            curio: '◆',
            danger_curio: '×',
            empty_h: '─',
            empty_v: '│',
            empty_dot: '·',
            route_h: '━',
            route_v: '┃',
            route_dot: '•',
            crown: "❖",
            ok: "✓",
            missing: "✗",
        }
    }

    pub const fn ascii() -> Self {
        Self {
            player: '@',
            secret_room: '*',
            secret_door: '?',
            quest: 'm',
            battle: '!',
            boss: 'B',
            trap: '^',
            obstacle: '#',
            hunger: 'f',
            curio: 'o',
            danger_curio: 'X',
            empty_h: '-',
            empty_v: '|',
            empty_dot: '.',
            route_h: '=',
            route_v: '|',
            route_dot: '+',
            crown: "*",
            ok: "+",
            missing: "x",
        }
    }

    pub const fn for_mode(ascii: bool) -> Self {
        if ascii {
            Self::ascii()
        } else {
            Self::unicode()
        }
    }
}
