use std::fmt;
use std::str::FromStr;

/// A key that can start a recording from inside any other app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    ctrl: bool,
    alt: bool,
    shift: bool,
    key: Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A to Z or 0 to 9.
    Character(char),
    /// F1 to F12.
    Function(u8),
}

impl Shortcut {
    /// Nothing when the keys would get in the way of typing: a letter needs Ctrl or Alt.
    pub fn new(ctrl: bool, alt: bool, shift: bool, key: Key) -> Option<Self> {
        let usable = match key {
            Key::Character(c) => (c.is_ascii_uppercase() || c.is_ascii_digit()) && (ctrl || alt),
            Key::Function(n) => (1..=12).contains(&n),
        };
        usable.then_some(Self {
            ctrl,
            alt,
            shift,
            key,
        })
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (held, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if held {
                f.write_str(name)?;
            }
        }
        match self.key {
            Key::Character(c) => write!(f, "{c}"),
            Key::Function(n) => write!(f, "F{n}"),
        }
    }
}

impl FromStr for Shortcut {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        let mut rest = text;
        while let Some((modifier, after)) = rest.split_once('+') {
            match modifier {
                "Ctrl" => ctrl = true,
                "Alt" => alt = true,
                "Shift" => shift = true,
                _ => return Err(()),
            }
            rest = after;
        }
        let mut letters = rest.chars();
        let key = match (letters.next(), letters.as_str()) {
            (Some(c), "") => Key::Character(c),
            (Some('F'), number) => Key::Function(number.parse().map_err(|_| ())?),
            _ => return Err(()),
        };
        Self::new(ctrl, alt, shift, key).ok_or(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_reads_back_what_it_shows() {
        for text in ["Ctrl+Alt+R", "Alt+F", "Ctrl+Shift+7", "F9", "Shift+F12"] {
            assert_eq!(text.parse::<Shortcut>().unwrap().to_string(), text);
        }
    }

    #[test]
    fn keys_that_are_needed_for_typing_are_refused() {
        for text in ["R", "Shift+R", "F13", "Ctrl+あ", "Ctrl+", "", "Win+R"] {
            assert_eq!(text.parse::<Shortcut>(), Err(()), "{text}");
        }
    }
}
