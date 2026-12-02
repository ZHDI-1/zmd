use crate::config::Theme;
use crossterm::style::Color;

pub const THEMES: [Theme; 9] = [
    Theme::GruvboxLight,
    Theme::GruvboxDark,
    Theme::CatppuccinLatte,
    Theme::CatppuccinMocha,
    Theme::OneLight,
    Theme::GithubLight,
    Theme::Paper,
    Theme::Sepia,
    Theme::Terminal,
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SyntaxTheme {
    #[default]
    GruvboxLight,
    GruvboxDark,
    OneHalfLight,
    Github,
}

impl SyntaxTheme {
    pub const fn is_light(self) -> bool {
        !matches!(self, Self::GruvboxDark)
    }
}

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
    Callout(u8),
    Popup,
    Selected,
    Found,
}

#[derive(Clone, Copy)]
struct Semantic {
    danger: Color,
    info: Color,
    success: Color,
    important: Color,
    warning: Color,
    quote: Color,
    inline_code: Color,
}

impl Semantic {
    fn from_hex([danger, info, success, important, warning, quote, inline_code]: [u32; 7]) -> Self {
        Self {
            danger: rgb(danger),
            info: rgb(info),
            success: rgb(success),
            important: rgb(important),
            warning: rgb(warning),
            quote: rgb(quote),
            inline_code: rgb(inline_code),
        }
    }

    fn slot(&self, slot: u8) -> Color {
        match slot % 6 {
            0 => self.danger,
            1 => self.info,
            2 => self.success,
            3 => self.important,
            4 => self.warning,
            _ => self.quote,
        }
    }
}

#[derive(Clone)]
pub struct Palette {
    pub name: &'static str,
    pub bg: Color,
    pub text: Color,
    pub light: bool,
    pub syntax: SyntaxTheme,
    muted: Color,
    guide: Color,
    code: Color,
    zebra: Color,
    headings: [Color; 6],
    semantic: Semantic,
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
        let (name, light, syntax, base, headings, semantic) = match theme {
            Theme::Auto | Theme::GruvboxDark => (
                "gruvbox-dark",
                false,
                SyntaxTheme::GruvboxDark,
                [0x282828, 0xebdbb2, 0xa89984, 0x665c54, 0x32302f, 0x2d2b29],
                [0xfabd2f, 0x83a598, 0xb8bb26, 0xd3869b, 0xfe8019, 0x8ec07c],
                [
                    0xfc6553, 0x83a598, 0xb8bb26, 0xd3869b, 0xfabd2f, 0x8ec07c, 0xfe8019,
                ],
            ),
            Theme::GruvboxLight => (
                "gruvbox-light",
                true,
                SyntaxTheme::GruvboxLight,
                [0xfbf1c7, 0x3c3836, 0x665c54, 0xbdae93, 0xf2e5bc, 0xf6ecc6],
                [0x9d0006, 0x076678, 0x386c4d, 0x8f3f71, 0x9c4f0b, 0x5a6310],
                [
                    0x9d0006, 0x076678, 0x386c4d, 0x8f3f71, 0x9c4300, 0x5c534a, 0xaf3a03,
                ],
            ),
            Theme::CatppuccinLatte => (
                "catppuccin-latte",
                true,
                SyntaxTheme::GruvboxLight,
                [0xeff1f5, 0x272938, 0x55576c, 0xa9adc1, 0xe6e9ef, 0xeaeef4],
                [0x6c36a7, 0x175591, 0x255b3a, 0x96285b, 0x85450e, 0x2e575f],
                [
                    0xb51738, 0x175591, 0x255b3a, 0x6c36a7, 0x9a5204, 0x2e575f, 0xa14312,
                ],
            ),
            Theme::CatppuccinMocha => (
                "catppuccin-mocha",
                false,
                SyntaxTheme::GruvboxDark,
                [0x1e1e2e, 0xcdd6f4, 0xa6adc8, 0x626680, 0x262638, 0x232334],
                [0xcba6f7, 0x89b4fa, 0xa6e3a1, 0xf5c2e7, 0xfab387, 0x94e2d5],
                [
                    0xf38ba8, 0x89b4fa, 0xa6e3a1, 0xcba6f7, 0xf9e2af, 0x94e2d5, 0xfab387,
                ],
            ),
            Theme::OneLight => (
                "one-light",
                true,
                SyntaxTheme::OneHalfLight,
                [0xfafafa, 0x383a42, 0x616572, 0xa0a1a7, 0xf0f0f1, 0xf4f5f6],
                [0xca1243, 0x265fd4, 0xa626a4, 0x0171a1, 0x2c7830, 0x8e5f00],
                [
                    0xca1243, 0x265fd4, 0x2c7830, 0xa626a4, 0x8e5f00, 0x0171a1, 0xb83227,
                ],
            ),
            Theme::GithubLight => (
                "github-light",
                true,
                SyntaxTheme::Github,
                [0xffffff, 0x1f2328, 0x59636e, 0xc2cbd4, 0xf6f8fa, 0xf9fafb],
                [0x0550ae, 0x0969da, 0x8250df, 0x1a7f37, 0x9a6700, 0x59636e],
                [
                    0xcf222e, 0x0969da, 0x1a7f37, 0x8250df, 0x9a6700, 0x59636e, 0xbc4c00,
                ],
            ),
            Theme::Paper => (
                "paper",
                true,
                SyntaxTheme::GruvboxLight,
                [0xfcfcf9, 0x22232a, 0x565661, 0xb7b8be, 0xf1f2f4, 0xf6f7f8],
                [0x253d79, 0x185a81, 0x265c53, 0x793b70, 0x84320c, 0x43561b],
                [
                    0xb42318, 0x185a81, 0x265c53, 0x793b70, 0x9a4a06, 0x4b5563, 0x84320c,
                ],
            ),
            Theme::Sepia => (
                "sepia",
                true,
                SyntaxTheme::GruvboxLight,
                [0xf4e6cd, 0x33251e, 0x635044, 0xad957e, 0xe9dac0, 0xefe2ca],
                [0x762f2d, 0x254f62, 0x375840, 0x753955, 0x793a0e, 0x4d561b],
                [
                    0x9e2320, 0x254f62, 0x2f5d40, 0x753955, 0x8a4b08, 0x5b5548, 0x793a0e,
                ],
            ),
            Theme::Terminal => {
                let (headings, semantic) = if terminal_light {
                    (
                        [
                            Color::DarkRed,
                            Color::DarkBlue,
                            Color::DarkGreen,
                            Color::DarkMagenta,
                            Color::DarkYellow,
                            Color::DarkCyan,
                        ],
                        Semantic {
                            danger: Color::DarkRed,
                            info: Color::DarkBlue,
                            success: Color::DarkGreen,
                            important: Color::DarkMagenta,
                            warning: Color::DarkYellow,
                            quote: Color::DarkCyan,
                            inline_code: Color::DarkYellow,
                        },
                    )
                } else {
                    (
                        [
                            Color::Red,
                            Color::Cyan,
                            Color::Green,
                            Color::Magenta,
                            Color::Yellow,
                            Color::Blue,
                        ],
                        Semantic {
                            danger: Color::Red,
                            info: Color::Cyan,
                            success: Color::Green,
                            important: Color::Magenta,
                            warning: Color::Yellow,
                            quote: Color::Blue,
                            inline_code: Color::Yellow,
                        },
                    )
                };
                return Self {
                    name: "terminal",
                    bg: Color::Reset,
                    text: Color::Reset,
                    light: terminal_light,
                    syntax: if terminal_light {
                        SyntaxTheme::GruvboxLight
                    } else {
                        SyntaxTheme::GruvboxDark
                    },
                    muted: if terminal_light {
                        Color::DarkGrey
                    } else {
                        Color::Grey
                    },
                    guide: Color::DarkGrey,
                    code: Color::Reset,
                    zebra: Color::Reset,
                    headings,
                    semantic,
                };
            }
        };
        let [bg, text, muted, guide, code, zebra] = base.map(rgb);
        Self {
            name,
            bg,
            text,
            light,
            syntax,
            muted,
            guide,
            code,
            zebra,
            headings: headings.map(rgb),
            semantic: Semantic::from_hex(semantic),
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
            Surface::Highlight => mix(
                self.bg,
                self.semantic.warning,
                if self.light { 0.16 } else { 0.17 },
            ),
            Surface::Spoiler => mix(self.bg, self.muted, 0.13),
            Surface::LineHighlight => mix(self.code, self.semantic.info, 0.16),
            Surface::Zebra => self.zebra,
            Surface::Card => mix(self.bg, self.muted, if self.light { 0.035 } else { 0.055 }),
            Surface::CardAlt => mix(self.bg, self.muted, if self.light { 0.03 } else { 0.045 }),
            Surface::CardBand => mix(self.bg, self.muted, if self.light { 0.075 } else { 0.095 }),
            Surface::Folded => mix(
                self.bg,
                self.semantic.info,
                if self.light { 0.10 } else { 0.14 },
            ),
            Surface::Header => mix(
                self.bg,
                self.semantic.info,
                if self.light { 0.08 } else { 0.12 },
            ),
            Surface::Popup => mix(self.bg, self.muted, if self.light { 0.05 } else { 0.07 }),
            Surface::Callout(slot) => mix(
                self.bg,
                self.semantic.slot(slot),
                if self.light { 0.06 } else { 0.08 },
            ),
            Surface::Insert => mix(
                self.bg,
                self.semantic.success,
                if self.light { 0.14 } else { 0.16 },
            ),
            Surface::Delete => mix(
                self.bg,
                self.semantic.danger,
                if self.light { 0.13 } else { 0.17 },
            ),
            Surface::Found => mix(self.bg, self.semantic.warning, 0.24),
            Surface::Selected => mix(self.bg, self.semantic.info, 0.24),
        }
    }

    fn heading(&self, level: u8) -> Color {
        self.headings[usize::from(level.saturating_sub(1)).min(5)]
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
            Role::Link | Role::Node => self.semantic.info,
            Role::Code => self.semantic.inline_code,
            Role::Heading(level) => self.heading(level),
            Role::Callout(slot) => self.semantic.slot(slot),
            Role::Syntax([r, g, b]) if self.bg != Color::Reset => Color::Rgb { r, g, b },
            Role::Syntax([r, g, b]) => {
                if r.abs_diff(g).max(g.abs_diff(b)).max(b.abs_diff(r)) < 22 {
                    self.text
                } else if r >= g && r >= b {
                    self.semantic.danger
                } else if g >= b {
                    self.semantic.success
                } else {
                    self.semantic.info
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
