//! Keyboard shortcuts Dock handles before the page sees them.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Switch to the app at this position (from 0).
    Switch(usize),
    Next,
    Previous,
    Reload,
    /// Back to the app's start page.
    Home,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Find,
    Quit,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
    pub logo: bool,
}

/// `key` is the key without modifiers applied: a character, or `Tab`.
pub fn action(key: &str, mods: Mods) -> Option<Action> {
    if !mods.control || mods.alt || mods.logo {
        return None;
    }
    if key == "Tab" {
        return Some(if mods.shift { Action::Previous } else { Action::Next });
    }
    // "+" is Shift+= on most layouts, so it comes with or without Shift.
    if key == "+" || key == "=" {
        return Some(Action::ZoomIn);
    }
    if mods.shift {
        return None;
    }
    Some(match key.to_lowercase().as_str() {
        "r" => Action::Reload,
        "w" => Action::Home,
        "-" => Action::ZoomOut,
        "0" => Action::ZoomReset,
        "f" => Action::Find,
        "q" => Action::Quit,
        digit => match digit.parse::<usize>() {
            Ok(n @ 1..=9) => Action::Switch(n - 1),
            _ => return None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Mods = Mods { control: true, shift: false, alt: false, logo: false };
    const CTRL_SHIFT: Mods = Mods { shift: true, ..CTRL };

    #[test]
    fn matches_shortcuts() {
        assert_eq!(action("1", CTRL), Some(Action::Switch(0)));
        assert_eq!(action("9", CTRL), Some(Action::Switch(8)));
        assert_eq!(action("Tab", CTRL), Some(Action::Next));
        assert_eq!(action("Tab", CTRL_SHIFT), Some(Action::Previous));
        assert_eq!(action("=", CTRL), Some(Action::ZoomIn));
        assert_eq!(action("=", CTRL_SHIFT), Some(Action::ZoomIn));
        assert_eq!(action("0", CTRL), Some(Action::ZoomReset));
        assert_eq!(action("R", CTRL), Some(Action::Reload));
    }

    #[test]
    fn leaves_everything_else_to_the_page() {
        assert_eq!(action("1", Mods::default()), None);
        assert_eq!(action("Tab", Mods::default()), None);
        assert_eq!(action("c", CTRL), None);
        assert_eq!(action("k", CTRL), None);
        assert_eq!(action("r", CTRL_SHIFT), None);
        assert_eq!(action("1", Mods { alt: true, ..CTRL }), None);
        assert_eq!(action("1", Mods { logo: true, ..CTRL }), None);
        assert_eq!(action("10", CTRL), None);
    }
}
