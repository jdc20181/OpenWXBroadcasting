//! Keyboard shortcuts the operator can reassign (Settings > Shortcuts): take, next, previous,
//! black, Severe Mode and the other on-air keys. Defaults match the keys the app always had;
//! `Settings.shortcuts` holds only the ones the operator changed ("" turns a key off).
use std::collections::BTreeMap;

/// (action id, label, default chord, where it works).
pub const ACTIONS: [(&str, &str, &str, &str); 16] = [
    ("next", "Next scene", "space", "Show Builder and output window"),
    ("prev", "Previous scene", "left", "Show Builder and output window"),
    ("take", "Take to air (same as the Take button)", "ctrl+enter", "Anywhere"),
    ("black", "Black on / off", "ctrl+b", "Anywhere"),
    ("severe", "Severe Mode on / off", "f9", "Anywhere"),
    ("bars", "Bars and tone on / off", "", "Anywhere"),
    ("record", "Record on / off", "ctrl+r", "Anywhere"),
    ("refresh", "Refresh radar", "f5", "Anywhere"),
    ("output", "Open or close the output window", "f10", "Anywhere"),
    ("map", "Live map to air", "ctrl+m", "Anywhere"),
    ("quick1", "Quick take 1 (newest graphic aired)", "alt+1", "Anywhere"),
    ("quick2", "Quick take 2", "alt+2", "Anywhere"),
    ("quick3", "Quick take 3", "alt+3", "Anywhere"),
    ("quick4", "Quick take 4", "alt+4", "Anywhere"),
    ("quick5", "Quick take 5", "alt+5", "Anywhere"),
    ("quickbar", "Show or hide the quick-take bar", "f8", "Anywhere"),
];

/// Keys the app keeps for itself (workspaces, settings, developer and bug-report keys).
/// Editing keys (copy, paste, undo, save...) are kept too.
pub const RESERVED: [&str; 19] = ["ctrl+1", "ctrl+2", "ctrl+3", "ctrl+4", "ctrl+5", "ctrl+6", "ctrl+7", "ctrl+,", "ctrl+shift+d", "ctrl+shift+b", "escape", "ctrl+z", "ctrl+y", "ctrl+s", "ctrl+d", "ctrl+c", "ctrl+v", "ctrl+x", "ctrl+a"];

/// A keystroke as a chord string: "ctrl+shift+b", "f9", "space".
pub fn chord(ks: &gpui_kit::Keystroke) -> String {
    let mut parts = Vec::new();
    if ks.modifiers.control || ks.modifiers.platform {
        parts.push("ctrl".to_string());
    }
    if ks.modifiers.alt {
        parts.push("alt".to_string());
    }
    if ks.modifiers.shift {
        parts.push("shift".to_string());
    }
    parts.push(ks.key.to_lowercase());
    parts.join("+")
}

/// A modifier key pressed on its own (not a finished chord).
pub fn is_modifier_only(ks: &gpui_kit::Keystroke) -> bool {
    matches!(ks.key.as_str(), "control" | "shift" | "alt" | "platform" | "ctrl" | "cmd" | "super" | "fn")
}

/// The chord in use for an action.
pub fn chord_for<'a>(overrides: &'a BTreeMap<String, String>, action: &str) -> &'a str {
    if let Some(c) = overrides.get(action) {
        return c.as_str();
    }
    ACTIONS.iter().find(|a| a.0 == action).map(|a| a.2).unwrap_or("")
}

/// The action a chord runs, if any.
pub fn action_for(overrides: &BTreeMap<String, String>, chord: &str) -> Option<&'static str> {
    if chord.is_empty() {
        return None;
    }
    ACTIONS.iter().map(|a| a.0).find(|a| chord_for(overrides, a) == chord)
}

/// Readable label: "Ctrl+Shift+B", "F9", "Space", "Off".
pub fn label(chord: &str) -> String {
    if chord.is_empty() {
        return "Off".into();
    }
    chord
        .split('+')
        .map(|p| match p {
            "ctrl" => "Ctrl".to_string(),
            "alt" => "Alt".to_string(),
            "shift" => "Shift".to_string(),
            "space" => "Space".to_string(),
            "enter" => "Enter".to_string(),
            "left" => "Left".to_string(),
            "right" => "Right".to_string(),
            "up" => "Up".to_string(),
            "down" => "Down".to_string(),
            "pageup" => "Page Up".to_string(),
            "pagedown" => "Page Down".to_string(),
            p if p.len() == 1 => p.to_uppercase(),
            p => {
                let mut c = p.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Assign `chord` to `action`. Another action using the same chord is turned off (and named in
/// the result) so one key never does two things. Reserved keys are refused.
pub fn assign(overrides: &mut BTreeMap<String, String>, action: &str, chord: &str) -> Result<Option<&'static str>, String> {
    if RESERVED.contains(&chord) {
        return Err(format!("{} is kept for the app itself", label(chord)));
    }
    // Keys that work anywhere need Ctrl, Alt or an F key, so typing in a box never sets them off.
    let fkey = chord.rsplit('+').next().is_some_and(|k| k.len() > 1 && k.starts_with('f') && k[1..].chars().all(|c| c.is_ascii_digit()));
    if !matches!(action, "next" | "prev") && !chord.contains("ctrl+") && !chord.contains("alt+") && !fkey {
        return Err(format!("Use Ctrl, Alt or an F key for this one ({} alone would fire while typing)", label(chord)));
    }
    let taken = action_for(overrides, chord).filter(|a| *a != action);
    if let Some(other) = taken {
        overrides.insert(other.to_string(), String::new());
    }
    let default = ACTIONS.iter().find(|a| a.0 == action).map(|a| a.2).unwrap_or("");
    if chord == default {
        overrides.remove(action);
    } else {
        overrides.insert(action.to_string(), chord.to_string());
    }
    Ok(taken)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keys_are_unique_and_not_reserved() {
        let mut seen = std::collections::HashSet::new();
        for (id, _, chord, _) in ACTIONS {
            assert!(!RESERVED.contains(&chord), "{id} uses a reserved key");
            assert!(chord.is_empty() || seen.insert(chord), "{id}: {chord} used twice");
        }
        let none = BTreeMap::new();
        assert_eq!(action_for(&none, "ctrl+m"), Some("map"));
        assert_eq!(action_for(&none, "alt+3"), Some("quick3"));
        assert_eq!(action_for(&none, "f8"), Some("quickbar"));
    }

    #[test]
    fn reassigning_moves_the_key_and_frees_clashes() {
        let mut o = BTreeMap::new();
        assert_eq!(action_for(&o, "ctrl+b"), Some("black"));
        assert_eq!(assign(&mut o, "severe", "ctrl+b"), Ok(Some("black")));
        assert_eq!(action_for(&o, "ctrl+b"), Some("severe"));
        assert_eq!(chord_for(&o, "black"), "");
        assert_eq!(action_for(&o, "f9"), None);
        assert!(assign(&mut o, "next", "ctrl+1").is_err());
        assert_eq!(assign(&mut o, "severe", "f9"), Ok(None));
        assert!(!o.contains_key("severe"));
        assert_eq!(label("ctrl+shift+b"), "Ctrl+Shift+B");
        assert_eq!(label("f9"), "F9");
        assert_eq!(label(""), "Off");
        assert!(assign(&mut o, "black", "b").is_err());
        assert!(assign(&mut o, "next", "n").is_ok());
    }
}
