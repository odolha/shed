//! Commands and their default keys. Bindings become configurable in `shed.toml`.

use std::collections::BTreeMap;

use gpui::{Action, App, KeyBinding, Keystroke, actions};

actions!(
    shed,
    [
        Copy,
        Paste,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ScrollPageUp,
        ScrollPageDown,
        NewTab,
        NewProjectTab,
        CloseTab,
        ClosePane,
        NextTab,
        PrevTab,
        SplitRight,
        SplitDown,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        NewBench,
        CloseBench,
        HideBench,
        RenameTab,
        RenameBench,
        OpenLogbook,
        ToggleSetup,
        ShowShed,
        SearchScrollback,
        PrevBlock,
        NextBlock,
        Quit,
        ToggleBookmarks,
        TabMenu,
        SearchEverywhere,
        LocateFile,
        SwitchSuite,
    ]
);

/// Switches to the suite at this position (0-based), asking first as the
/// switcher does.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = shed, no_json)]
pub struct SwitchSuiteAt(pub usize);

/// Activates the tab at this position (0-based).
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = shed, no_json)]
pub struct ActivateTab(pub usize);

/// Raises the window of the bench at this position (0-based).
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = shed, no_json)]
pub struct FocusBench(pub usize);

/// The default keymap: key → action name. `shed.toml`'s `[keys]` merges over it.
pub const DEFAULT_KEYS: &[(&str, &str)] = &[
    ("ctrl-shift-c", "copy"),
    ("ctrl-shift-v", "paste"),
    ("shift-insert", "paste"),
    ("ctrl-=", "zoom_in"),
    ("ctrl-+", "zoom_in"),
    ("ctrl--", "zoom_out"),
    ("ctrl-0", "zoom_reset"),
    // From command to command in a terminal, message to message in an AI tab.
    ("ctrl-shift-up", "prev_block"),
    ("ctrl-shift-down", "next_block"),
    ("shift-pageup", "scroll_page_up"),
    ("shift-pagedown", "scroll_page_down"),
    ("ctrl-r", "logbook"),
    ("ctrl-shift-f", "search"),
    // A project tab's search popup, in Both (the project view watches for it).
    ("shift shift", "search_everywhere"),
    // A project tab: the open file shown in Files, the folders down to it opened.
    ("alt-f1", "locate_file"),
    ("ctrl-shift-t", "new_tab"),
    ("ctrl-shift-w", "close_pane"),
    ("ctrl-tab", "next_tab"),
    ("ctrl-shift-tab", "prev_tab"),
    ("ctrl-pagedown", "next_tab"),
    ("ctrl-pageup", "prev_tab"),
    ("ctrl-shift-e", "split_right"),
    ("ctrl-shift-o", "split_down"),
    ("alt-left", "focus_left"),
    ("alt-right", "focus_right"),
    ("alt-up", "focus_up"),
    ("alt-down", "focus_down"),
    ("ctrl-shift-n", "new_bench"),
    ("ctrl-shift-q", "close_bench"),
    ("ctrl-shift-h", "hide_bench"),
    ("f2", "rename_tab"),
    ("shift-f2", "rename_bench"),
    ("shift-f10", "tab_menu"),
    ("ctrl-shift-s", "setup"),
    ("ctrl-shift-m", "bookmarks"),
    ("super-space", "shed"),
    ("ctrl-shift-space", "shed"),
    ("ctrl-alt-s", "switch_suite"),
    ("ctrl-1", "activate_tab_1"),
    ("ctrl-2", "activate_tab_2"),
    ("ctrl-3", "activate_tab_3"),
    ("ctrl-4", "activate_tab_4"),
    ("ctrl-5", "activate_tab_5"),
    ("ctrl-6", "activate_tab_6"),
    ("ctrl-7", "activate_tab_7"),
    ("ctrl-8", "activate_tab_8"),
    ("ctrl-9", "activate_tab_9"),
    ("super-1", "focus_bench_1"),
    ("super-2", "focus_bench_2"),
    ("super-3", "focus_bench_3"),
    ("super-4", "focus_bench_4"),
    ("super-5", "focus_bench_5"),
    ("super-6", "focus_bench_6"),
    ("super-7", "focus_bench_7"),
    ("super-8", "focus_bench_8"),
    ("super-9", "focus_bench_9"),
];

/// The default keymap on macOS: Cmd where Linux has Ctrl+Shift, as Mac
/// terminals do; Option stays the system's (for typing, and word moves).
pub const MAC_KEYS: &[(&str, &str)] = &[
    ("cmd-c", "copy"),
    ("cmd-v", "paste"),
    ("cmd-=", "zoom_in"),
    ("cmd-+", "zoom_in"),
    ("cmd--", "zoom_out"),
    ("cmd-0", "zoom_reset"),
    ("cmd-up", "prev_block"),
    ("cmd-down", "next_block"),
    ("shift-pageup", "scroll_page_up"),
    ("shift-pagedown", "scroll_page_down"),
    ("ctrl-r", "logbook"),
    ("cmd-f", "search"),
    ("shift shift", "search_everywhere"),
    ("alt-f1", "locate_file"),
    ("cmd-t", "new_tab"),
    ("cmd-w", "close_pane"),
    ("ctrl-tab", "next_tab"),
    ("ctrl-shift-tab", "prev_tab"),
    ("cmd-shift-]", "next_tab"),
    ("cmd-shift-[", "prev_tab"),
    ("cmd-d", "split_right"),
    ("cmd-shift-d", "split_down"),
    ("cmd-alt-left", "focus_left"),
    ("cmd-alt-right", "focus_right"),
    ("cmd-alt-up", "focus_up"),
    ("cmd-alt-down", "focus_down"),
    ("cmd-n", "new_bench"),
    ("cmd-shift-w", "close_bench"),
    ("cmd-shift-h", "hide_bench"),
    ("f2", "rename_tab"),
    ("shift-f2", "rename_bench"),
    ("shift-f10", "tab_menu"),
    ("cmd-shift-s", "setup"),
    ("cmd-shift-m", "bookmarks"),
    ("cmd-shift-space", "shed"),
    ("cmd-alt-s", "switch_suite"),
    ("cmd-q", "quit"),
    ("cmd-1", "activate_tab_1"),
    ("cmd-2", "activate_tab_2"),
    ("cmd-3", "activate_tab_3"),
    ("cmd-4", "activate_tab_4"),
    ("cmd-5", "activate_tab_5"),
    ("cmd-6", "activate_tab_6"),
    ("cmd-7", "activate_tab_7"),
    ("cmd-8", "activate_tab_8"),
    ("cmd-9", "activate_tab_9"),
    ("cmd-alt-1", "focus_bench_1"),
    ("cmd-alt-2", "focus_bench_2"),
    ("cmd-alt-3", "focus_bench_3"),
    ("cmd-alt-4", "focus_bench_4"),
    ("cmd-alt-5", "focus_bench_5"),
    ("cmd-alt-6", "focus_bench_6"),
    ("cmd-alt-7", "focus_bench_7"),
    ("cmd-alt-8", "focus_bench_8"),
    ("cmd-alt-9", "focus_bench_9"),
];

/// This system's default keymap.
pub fn default_keys() -> &'static [(&'static str, &'static str)] {
    if cfg!(target_os = "macos") { MAC_KEYS } else { DEFAULT_KEYS }
}

/// The binding of `key` to the action named `action`; `Ok(None)` for `"none"`.
pub fn binding(key: &str, action: &str) -> Result<Option<KeyBinding>, String> {
    for part in key.split_whitespace() {
        Keystroke::parse(part).map_err(|e| format!("key {key:?}: {e}"))?;
    }
    let (t, w) = (Some("Terminal"), Some("BenchWindow"));
    let numbered = |prefix: &str| {
        action.strip_prefix(prefix).and_then(|n| n.parse::<usize>().ok()).filter(|n| (1..=9).contains(n)).map(|n| n - 1)
    };
    Ok(Some(match action {
        "none" => return Ok(None),
        // Shift tapped twice is the project view's to see (within 300 ms,
        // nothing between); another key is bound as usual.
        "search_everywhere" if key == "shift shift" => return Ok(None),
        "search_everywhere" => KeyBinding::new(key, SearchEverywhere, Some("Project")),
        "locate_file" => KeyBinding::new(key, LocateFile, Some("Project")),
        "copy" => KeyBinding::new(key, Copy, t),
        "paste" => KeyBinding::new(key, Paste, t),
        // Any tab: a terminal zooms itself; the bench window zooms the others.
        "zoom_in" => KeyBinding::new(key, ZoomIn, w),
        "zoom_out" => KeyBinding::new(key, ZoomOut, w),
        "zoom_reset" => KeyBinding::new(key, ZoomReset, w),
        // A terminal jumps between commands, an AI tab between messages.
        "prev_block" => KeyBinding::new(key, PrevBlock, w),
        "next_block" => KeyBinding::new(key, NextBlock, w),
        "scroll_page_up" => KeyBinding::new(key, ScrollPageUp, t),
        "scroll_page_down" => KeyBinding::new(key, ScrollPageDown, t),
        "search" => KeyBinding::new(key, SearchScrollback, t),
        // Only at a shell prompt: in vim and other programs the key is theirs.
        "logbook" => KeyBinding::new(key, OpenLogbook, Some("Terminal && at_prompt")),
        "new_tab" => KeyBinding::new(key, NewTab, w),
        "new_project_tab" => KeyBinding::new(key, NewProjectTab, w),
        "close_tab" => KeyBinding::new(key, CloseTab, w),
        "close_pane" => KeyBinding::new(key, ClosePane, w),
        "next_tab" => KeyBinding::new(key, NextTab, w),
        "prev_tab" => KeyBinding::new(key, PrevTab, w),
        "split_right" => KeyBinding::new(key, SplitRight, w),
        "split_down" => KeyBinding::new(key, SplitDown, w),
        "focus_left" => KeyBinding::new(key, FocusLeft, w),
        "focus_right" => KeyBinding::new(key, FocusRight, w),
        "focus_up" => KeyBinding::new(key, FocusUp, w),
        "focus_down" => KeyBinding::new(key, FocusDown, w),
        // Benches are made from Shed.
        "new_bench" => KeyBinding::new(key, NewBench, Some("ShedWindow")),
        "close_bench" => KeyBinding::new(key, CloseBench, w),
        "hide_bench" => KeyBinding::new(key, HideBench, w),
        "rename_tab" => KeyBinding::new(key, RenameTab, w),
        "rename_bench" => KeyBinding::new(key, RenameBench, w),
        "tab_menu" => KeyBinding::new(key, TabMenu, w),
        "setup" => KeyBinding::new(key, ToggleSetup, w),
        "bookmarks" => KeyBinding::new(key, ToggleBookmarks, w),
        // "pegboard" from before Shed had its own window.
        "shed" | "pegboard" => KeyBinding::new(key, ShowShed, w),
        // Closes Shed, as closing its window does (asking first).
        "quit" => KeyBinding::new(key, Quit, None),
        // In any of Shed's windows: the Shed window comes forward with the
        // suite switcher open, or switches (suite_1…9, unbound by default).
        "switch_suite" => KeyBinding::new(key, SwitchSuite, None),
        _ => {
            if let Some(i) = numbered("activate_tab_") {
                KeyBinding::new(key, ActivateTab(i), w)
            } else if let Some(i) = numbered("focus_bench_") {
                KeyBinding::new(key, FocusBench(i), w)
            } else if let Some(i) = numbered("suite_") {
                KeyBinding::new(key, SwitchSuiteAt(i), None)
            } else {
                return Err(format!("key {key:?}: unknown action {action:?}"));
            }
        }
    }))
}

/// Replaces every binding with the defaults merged with `overrides`.
/// Returns problems with the overrides; the rest still apply.
pub fn bind_keys(cx: &mut App, overrides: &BTreeMap<String, String>) -> Vec<String> {
    let mut keymap: BTreeMap<String, String> =
        default_keys().iter().map(|(k, a)| (k.to_string(), a.to_string())).collect();
    keymap.extend(overrides.iter().map(|(k, a)| (k.clone(), a.clone())));
    let mut errors = Vec::new();
    let mut bindings = Vec::new();
    for (key, action) in &keymap {
        match binding(key, action) {
            Ok(Some(b)) => bindings.push(b),
            Ok(None) => {}
            Err(e) => errors.push(e),
        }
    }
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_binding_is_valid() {
        for (key, action) in DEFAULT_KEYS.iter().chain(MAC_KEYS) {
            // Shift twice has no binding: the project view sees it.
            let expected = *key != "shift shift";
            assert!(matches!(binding(key, action), Ok(b) if b.is_some() == expected), "{key} = {action}");
        }
        assert!(matches!(binding("ctrl-alt-s", "search_everywhere"), Ok(Some(_))));
        assert!(matches!(binding("ctrl-alt-1", "suite_1"), Ok(Some(_))));
        assert!(binding("ctrl-alt-0", "suite_0").is_err());
    }

    #[test]
    fn bad_bindings_are_reported() {
        assert!(binding("ctrl-x", "no_such_action").is_err());
        assert!(binding("hyper-x", "copy").is_err());
        assert!(binding("ctrl-x", "activate_tab_10").is_err());
        assert!(matches!(binding("ctrl-x", "none"), Ok(None)));
    }
}
