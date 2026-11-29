use crate::config::Theme;
use crossterm::style::Color;

pub const THEMES: [Theme; 7] = [
    Theme::GruvboxLight,
    Theme::GruvboxDark,
    Theme::CatppuccinLatte,
    Theme::CatppuccinMocha,
    Theme::Paper,
    Theme::Sepia,
    Theme::Terminal,
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Role {
    #[default]
    Text,
    Muted,
    Guide,
    Link,
    Code,
    Rule,
    Node,
    Edge,
    Heading(u8),
    Callout(u8),
    Syntax([u8; 3]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Surface {
    Chrome,
    Code,
    CodeHeader,
    InlineCode,
    Highlight,
    Spoiler,
    LineHighlight,
    Insert,
    Delete,
    Header,
    Zebra,
    Card,
    CardAlt,
    CardBand,
    Folded,
    Heading(u8),
    Callout(u8),
    Popup,
    Selected,
    Found,
}

#[derive(Clone)]
pub struct Palette {
    pub name: &'static str,
    pub bg: Color,
    pub text: Color,
    pub light: bool,
    muted: Color,
    guide: Color,
    code: Color,
    zebra: Color,
    accents: [Color; 6],
}

fn rgb(hex: u32) -> Color {
    Color::Rgb {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
    }
}

pub(crate) fn xterm_index(r: u8, g: u8, b: u8) -> u8 {
    const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let rgb = [r, g, b];
    let indices = rgb.map(|value| {
        CUBE.iter()
            .enumerate()
            .min_by_key(|&(_, step)| value.abs_diff(*step))
            .unwrap()
            .0
    });
    let [ri, gi, bi] = indices;
    let distance = |other: [u8; 3]| {
        rgb.into_iter()
            .zip(other)
            .map(|(a, b)| i32::from(a.abs_diff(b)).pow(2))
            .sum::<i32>()
    };
    let sum = i32::from(r) + i32::from(g) + i32::from(b);
    let gray = ((sum - 24 + 15) / 30).clamp(0, 23) as u8;
    if distance([8 + gray * 10; 3]) < distance(indices.map(|index| CUBE[index])) {
        232 + gray
    } else {
        (16 + 36 * ri + 6 * gi + bi) as u8
    }
}

fn channels(color: Color) -> Option<[f64; 3]> {
    match color {
        Color::Rgb { r, g, b } => Some([r, g, b].map(f64::from)),
        _ => None,
    }
}

fn luminance(color: Color) -> Option<f64> {
    let [r, g, b] = channels(color)?.map(|v| {
        let v = v / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    Some(0.2126 * r + 0.7152 * g + 0.0722 * b)
}

pub fn contrast(a: Color, b: Color) -> Option<f64> {
    let (a, b) = (luminance(a)?, luminance(b)?);
    Some((a.max(b) + 0.05) / (a.min(b) + 0.05))
}

pub fn light_background(r: u8, g: u8, b: u8) -> bool {
    luminance(Color::Rgb { r, g, b }).is_some_and(|value| value > 0.38)
}

fn mix(a: Color, b: Color, amount: f64) -> Color {
    match (channels(a), channels(b)) {
        (Some(a), Some(b)) => {
            let [r, g, b] =
                std::array::from_fn(|i| (a[i] * (1.0 - amount) + b[i] * amount).round() as u8);
            Color::Rgb { r, g, b }
        }
        _ => a,
    }
}

impl Palette {
    pub fn new(theme: Theme, terminal_light: bool) -> Self {
        let theme = match theme {
            Theme::Auto if terminal_light => Theme::GruvboxLight,
            Theme::Auto => Theme::GruvboxDark,
            explicit => explicit,
        };
        let (name, light, base, accent) = match theme {
            Theme::Auto | Theme::GruvboxDark => (
                "gruvbox-dark",
                false,
                [0x282828, 0xebdbb2, 0xa89984, 0x665c54, 0x32302f, 0x2d2b29],
                [0xfabd2f, 0x83a598, 0x8ec07c, 0xd3869b, 0xfe8019, 0xb8bb26],
            ),
            Theme::GruvboxLight => (
                "gruvbox-light",
                true,
                [0xfbf1c7, 0x3c3836, 0x665c54, 0xbdae93, 0xf2e5bc, 0xf6ecc6],
                [0x9d0006, 0x076678, 0x386c4d, 0x8f3f71, 0x9c4f0b, 0x5a6310],
            ),
            Theme::CatppuccinLatte => (
                "catppuccin-latte",
                true,
                [0xeff1f5, 0x272938, 0x55576c, 0xa9adc1, 0xe6e9ef, 0xeaeef4],
                [0x6c36a7, 0x175591, 0x255b3a, 0x96285b, 0x85450e, 0x2e575f],
            ),
            Theme::CatppuccinMocha => (
                "catppuccin-mocha",
                false,
                [0x1e1e2e, 0xcdd6f4, 0xa6adc8, 0x626680, 0x262638, 0x232334],
                [0xcba6f7, 0x89b4fa, 0xa6e3a1, 0xf5c2e7, 0xfab387, 0x94e2d5],
            ),
            Theme::Paper => (
                "paper",
                true,
                [0xfcfcf9, 0x22232a, 0x565661, 0xb7b8be, 0xf1f2f4, 0xf6f7f8],
                [0x253d79, 0x185a81, 0x265c53, 0x793b70, 0x84320c, 0x43561b],
            ),
            Theme::Sepia => (
                "sepia",
                true,
                [0xf4e6cd, 0x33251e, 0x635044, 0xad957e, 0xe9dac0, 0xefe2ca],
                [0x762f2d, 0x254f62, 0x375840, 0x753955, 0x793a0e, 0x4d561b],
            ),
            Theme::Terminal => {
                let accents = if terminal_light {
                    [
                        Color::DarkRed,
                        Color::DarkGreen,
                        Color::DarkBlue,
                        Color::DarkMagenta,
                        Color::DarkYellow,
                        Color::DarkCyan,
                    ]
                } else {
                    [
                        Color::Red,
                        Color::Green,
                        Color::Cyan,
                        Color::Magenta,
                        Color::Yellow,
                        Color::Blue,
                    ]
                };
                return Self {
                    name: "terminal",
                    bg: Color::Reset,
                    text: Color::Reset,
                    light: terminal_light,
                    muted: if terminal_light {
                        Color::DarkGrey
                    } else {
                        Color::Grey
                    },
                    guide: Color::DarkGrey,
                    code: Color::Reset,
                    zebra: Color::Reset,
                    accents,
                };
            }
        };
        let [bg, text, muted, guide, code, zebra] = base.map(rgb);
        Self {
            name,
            bg,
            text,
            light,
            muted,
            guide,
            code,
            zebra,
            accents: accent.map(rgb),
        }
    }

    pub fn surface(&self, surface: Surface) -> Color {
        if self.bg == Color::Reset {
            return match surface {
                Surface::Highlight => rgb(if self.light { 0xffe9a8 } else { 0x493a20 }),
                Surface::Spoiler => rgb(if self.light { 0xe2e2e2 } else { 0x373737 }),
                Surface::LineHighlight => rgb(if self.light { 0xdae9ff } else { 0x283b55 }),
                Surface::Found | Surface::Selected => {
                    if self.light {
                        Color::Grey
                    } else {
                        Color::DarkGrey
                    }
                }
                _ => Color::Reset,
            };
        }
        match surface {
            Surface::Chrome => mix(self.bg, self.muted, if self.light { 0.06 } else { 0.08 }),
            Surface::Code => self.code,
            Surface::CodeHeader => mix(self.code, self.muted, if self.light { 0.07 } else { 0.09 }),
            Surface::InlineCode => mix(self.bg, self.code, 0.88),
            Surface::Highlight => mix(self.bg, rgb(0xe3aa38), if self.light { 0.23 } else { 0.16 }),
            Surface::Spoiler => mix(self.bg, self.muted, 0.13),
            Surface::LineHighlight => mix(self.code, self.accents[1], 0.16),
            Surface::Zebra => self.zebra,
            Surface::Card => mix(self.bg, self.muted, if self.light { 0.035 } else { 0.055 }),
            Surface::CardAlt => mix(self.bg, self.muted, if self.light { 0.03 } else { 0.045 }),
            Surface::CardBand => mix(self.bg, self.muted, if self.light { 0.075 } else { 0.095 }),
            Surface::Folded => mix(
                self.bg,
                self.accents[1],
                if self.light { 0.10 } else { 0.14 },
            ),
            Surface::Header => mix(self.bg, self.accents[1], if self.light { 0.08 } else { 0.12 }),
            Surface::Popup => mix(self.bg, self.muted, if self.light { 0.05 } else { 0.07 }),
            Surface::Heading(level) => mix(self.bg, self.accent(level), 0.10),
            Surface::Callout(slot) => mix(
                self.bg,
                self.accents[usize::from(slot) % 6],
                if self.light { 0.06 } else { 0.08 },
            ),
            Surface::Insert => mix(self.bg, self.accents[2], if self.light { 0.14 } else { 0.16 }),
            Surface::Delete => mix(
                self.bg,
                rgb(if self.light { 0xa32124 } else { 0xe46b72 }),
                if self.light { 0.13 } else { 0.17 },
            ),
            Surface::Found => mix(self.bg, self.accents[4], 0.24),
            Surface::Selected => mix(self.bg, self.accents[1], 0.24),
        }
    }

    fn accent(&self, level: u8) -> Color {
        self.accents[usize::from(level.saturating_sub(1)).min(5)]
    }

    pub fn foreground(&self, role: Role, surface: Option<Surface>, focused: bool) -> Color {
        let color = match role {
            Role::Guide => {
                return mix(self.bg, self.guide, if self.light { 0.42 } else { 0.44 });
            }
            Role::Rule => {
                return mix(self.bg, self.guide, if self.light { 0.80 } else { 0.78 });
            }
            _ if !focused => self.muted,
            Role::Text => self.text,
            Role::Muted | Role::Edge => self.muted,
            Role::Link | Role::Node => self.accents[1],
            Role::Code => self.accents[4],
            Role::Heading(level) => self.accent(level),
            Role::Callout(slot) => self.accents[usize::from(slot) % 6],
            Role::Syntax([r, g, b]) if self.bg != Color::Reset => Color::Rgb { r, g, b },
            Role::Syntax([r, g, b]) => {
                if r.abs_diff(g).max(g.abs_diff(b)).max(b.abs_diff(r)) < 22 {
                    self.text
                } else {
                    self.accents[if r >= g && r >= b {
                        0
                    } else if g >= b {
                        1
                    } else {
                        2
                    }]
                }
            }
        };
        let bg = surface.map_or(self.bg, |surface| self.surface(surface));
        if self.bg == Color::Reset && bg != Color::Reset && channels(bg).is_none() {
            return if self.light {
                Color::Black
            } else {
                Color::White
            };
        }
        let color = if self.bg == Color::Reset && channels(bg).is_some() {
            rgb(match (self.light, role == Role::Text && focused) {
                (true, true) => 0x202020,
                (true, false) => 0x535353,
                (false, true) => 0xf4f4f4,
                (false, false) => 0xc2c2c2,
            })
        } else {
            color
        };
        if contrast(color, bg).is_none_or(|ratio| ratio >= 4.5) {
            return color;
        }
        let target = if light_background_from_color(bg) {
            rgb(0)
        } else {
            rgb(0xffffff)
        };
        let mut low = 0.0;
        let mut high = 1.0;
        for _ in 0..8 {
            let mid = (low + high) / 2.0;
            if contrast(mix(color, target, mid), bg).unwrap_or_default() >= 4.5 {
                high = mid;
            } else {
                low = mid;
            }
        }
        mix(color, target, high)
    }
}

fn light_background_from_color(color: Color) -> bool {
    luminance(color).is_some_and(|value| value > 0.179)
}
