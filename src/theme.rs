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
    Insert,
    Delete,
    Header,
    Zebra,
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
                [0x282828, 0xebdbb2, 0xbdae93, 0x70685a, 0x32302f, 0x302d2a],
                [0xfabd2f, 0x8ec07c, 0x83a598, 0xd3869b, 0xfe8019, 0xb8bb26],
            ),
            Theme::GruvboxLight => (
                "gruvbox-light",
                true,
                [0xfbf1c7, 0x3c3836, 0x65584b, 0xb6a989, 0xf2e5bc, 0xf5ebc5],
                [0x813318, 0x315942, 0x234e63, 0x72375c, 0x78440d, 0x49541d],
            ),
            Theme::CatppuccinLatte => (
                "catppuccin-latte",
                true,
                [0xeff1f5, 0x272938, 0x55576c, 0xa9adc1, 0xe6e9ef, 0xe9ecf3],
                [0x6c36a7, 0x255b3a, 0x175591, 0x96285b, 0x85450e, 0x2e575f],
            ),
            Theme::CatppuccinMocha => (
                "catppuccin-mocha",
                false,
                [0x1e1e2e, 0xcdd6f4, 0xa6adc8, 0x626680, 0x27273b, 0x252537],
                [0xcba6f7, 0xa6e3a1, 0x89b4fa, 0xf5c2e7, 0xfab387, 0x94e2d5],
            ),
            Theme::Paper => (
                "paper",
                true,
                [0xfcfcf9, 0x22232a, 0x565661, 0xb7b8be, 0xf1f2f4, 0xf5f6f7],
                [0x253d79, 0x265c53, 0x185a81, 0x793b70, 0x84320c, 0x43561b],
            ),
            Theme::Sepia => (
                "sepia",
                true,
                [0xf4e6cd, 0x33251e, 0x635044, 0xad957e, 0xe9dac0, 0xeee0c7],
                [0x762f2d, 0x375840, 0x254f62, 0x753955, 0x793a0e, 0x4d561b],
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
            Surface::Chrome | Surface::Code => self.code,
            Surface::Zebra => self.zebra,
            Surface::Header | Surface::Popup => mix(self.bg, self.accents[2], 0.11),
            Surface::Heading(level) => mix(self.bg, self.accent(level), 0.10),
            Surface::Callout(slot) => mix(self.bg, self.accents[usize::from(slot) % 6], 0.08),
            Surface::Insert => mix(self.bg, self.accents[1], 0.16),
            Surface::Delete => mix(
                self.bg,
                rgb(if self.light { 0xa32124 } else { 0xe46b72 }),
                0.17,
            ),
            Surface::Found => mix(self.bg, self.accents[4], 0.25),
            Surface::Selected => mix(self.bg, self.accents[2], 0.26),
        }
    }

    fn accent(&self, level: u8) -> Color {
        self.accents[usize::from(level.saturating_sub(1)).min(5)]
    }

    pub fn foreground(&self, role: Role, surface: Option<Surface>, focused: bool) -> Color {
        let color = match role {
            Role::Guide | Role::Rule => return self.guide,
            _ if !focused => self.muted,
            Role::Text => self.text,
            Role::Muted | Role::Edge => self.muted,
            Role::Link | Role::Node => self.accents[2],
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
        if self.bg == Color::Reset && bg != Color::Reset {
            return if self.light {
                Color::Black
            } else {
                Color::White
            };
        }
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
