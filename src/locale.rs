use std::env;

/// UI and documentation language resolved from standard Unix locale variables.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Lang {
    #[default]
    En,
    Zh,
}

impl Lang {
    /// Detect the active language from `LC_ALL`, `LC_MESSAGES`, `LANGUAGE`, and `LANG`.
    pub fn detect() -> Self {
        Self::from_env(|key| env::var(key).ok())
    }

    pub fn from_env<F>(get: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        if let Some(val) = get("LC_ALL").filter(|v| !v.trim().is_empty()) {
            return Self::from_locale(&val);
        }
        let lc_messages = get("LC_MESSAGES").filter(|v| !v.trim().is_empty());
        let lang = get("LANG").filter(|v| !v.trim().is_empty());
        let base = lc_messages.as_deref().or(lang.as_deref());
        // POSIX/GNU gettext: C or POSIX disables LANGUAGE fallbacks.
        if base.is_some_and(is_posix_locale) {
            return Self::En;
        }
        if let Some(list) = get("LANGUAGE").filter(|v| !v.trim().is_empty()) {
            for entry in list.split(':').map(str::trim).filter(|s| !s.is_empty()) {
                if is_posix_locale(entry) {
                    return Self::En;
                }
                if Self::from_locale(entry) == Self::Zh {
                    return Self::Zh;
                }
                if primary_subtag(entry) == "en" {
                    return Self::En;
                }
            }
        }
        base.map_or(Self::En, Self::from_locale)
    }

    pub fn from_locale(raw: &str) -> Self {
        if primary_subtag(raw) == "zh" {
            Self::Zh
        } else {
            Self::En
        }
    }

    pub const fn is_zh(self) -> bool {
        matches!(self, Self::Zh)
    }

    pub const fn pick<'a>(self, en: &'a str, zh: &'a str) -> &'a str {
        match self {
            Self::En => en,
            Self::Zh => zh,
        }
    }
}

fn is_posix_locale(raw: &str) -> bool {
    let base = raw
        .trim()
        .split(['.', '@'])
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    matches!(base.as_str(), "C" | "POSIX")
}

fn primary_subtag(raw: &str) -> String {
    raw.trim()
        .split(['.', '@', '_', '-'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_from<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|&&(k, _)| k == key)
                .map(|&(_, v)| v.to_string())
        }
    }

    #[test]
    fn resolves_posix_locale_precedence() {
        assert_eq!(Lang::from_env(env_from(&[])), Lang::En);
        assert_eq!(
            Lang::from_env(env_from(&[("LANG", "zh_CN.UTF-8")])),
            Lang::Zh
        );
        assert_eq!(
            Lang::from_env(env_from(&[("LANG", "zh_TW.UTF-8")])),
            Lang::Zh
        );
        assert_eq!(
            Lang::from_env(env_from(&[("LANG", "en_US.UTF-8")])),
            Lang::En
        );
        assert_eq!(
            Lang::from_env(env_from(&[
                ("LC_ALL", "C"),
                ("LC_MESSAGES", "zh_CN.UTF-8"),
                ("LANG", "zh_CN.UTF-8"),
            ])),
            Lang::En
        );
        assert_eq!(
            Lang::from_env(env_from(&[
                ("LC_ALL", "zh_HK.UTF-8"),
                ("LANG", "en_US.UTF-8"),
            ])),
            Lang::Zh
        );
        assert_eq!(
            Lang::from_env(env_from(&[
                ("LC_MESSAGES", "zh_CN.UTF-8"),
                ("LANG", "en_US.UTF-8"),
            ])),
            Lang::Zh
        );
        assert_eq!(
            Lang::from_env(env_from(&[
                ("LANGUAGE", "zh_CN:en_US"),
                ("LANG", "en_US.UTF-8"),
            ])),
            Lang::Zh
        );
        assert_eq!(
            Lang::from_env(env_from(&[
                ("LANGUAGE", "zh_CN:en_US"),
                ("LANG", "C.UTF-8"),
            ])),
            Lang::En
        );
        assert_eq!(
            Lang::from_env(env_from(&[
                ("LANGUAGE", "en_US:zh_CN"),
                ("LANG", "zh_CN.UTF-8"),
            ])),
            Lang::En
        );
    }
}
