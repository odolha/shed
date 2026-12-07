//! Background agents and the spending stop: which agents it stops (those
//! Claude left working in the background: they spend; commands and watches
//! do not, and go on), how the stop's notice names them, and the message
//! Shed sends Claude once the stop lets go, to start again those still
//! needed. That message goes in Shed's own tag (`<shed-note>`), so the
//! conversation shows it as Shed's (a note), never as the user's words.

use shed_model::StoppedAgent;

use crate::{Transcript, WorkKind, background_work};

/// The tag Shed's own messages to Claude go in.
pub const TAG: &str = "shed-note";

/// How much of an agent's prompt the message repeats.
pub const PROMPT_MAX: usize = 300;
/// How much of an agent's description the notice shows.
pub const DESCRIPTION_MAX: usize = 60;

/// How the message starts (and how the conversation knows it again).
const HEAD: &str = "Shed stopped these background agents when your spending limit was reached:";

/// The agents a conversation left working in the background, as Claude
/// Code knows them (its task id known): what the spending stop stops.
/// Commands and watches in the background are not among them, nor agents
/// Claude waits on within its turn (the interrupt ends those).
pub fn agents_to_stop(t: &Transcript) -> Vec<StoppedAgent> {
    background_work(&t.entries, &t.status)
        .into_iter()
        .filter(|w| w.kind == WorkKind::Agent)
        .filter_map(|w| {
            let (tool, run) = (w.tool?, w.run?);
            if !run.running() || !run.background || run.task.is_empty() {
                return None;
            }
            let description = tool.summary.strip_prefix("Agent: ").unwrap_or(&tool.summary).to_string();
            Some(StoppedAgent { task: run.task.clone(), description, agent: run.agent.clone(), prompt: tool.detail.clone(), session: None })
        })
        .collect()
}

/// `text` on one line (its whitespace one space each), cut to about `max`
/// characters: at a word when one ends near there, with "…".
pub fn shorten(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let cut: String = flat.chars().take(max).collect();
    // Back to the end of a word, unless that loses much.
    let at_word = cut.rfind(' ').filter(|&i| cut[..i].chars().count() * 5 >= max * 4).map_or(cut.as_str(), |i| &cut[..i]);
    format!("{}…", at_word.trim_end_matches([',', ';', ':', '.', ' ']))
}

/// Agents by their descriptions, shortened: `“a”, “b”`.
pub fn names(descriptions: &[&str]) -> String {
    descriptions.iter().map(|d| format!("“{}”", shorten(d, DESCRIPTION_MAX))).collect::<Vec<_>>().join(", ")
}

/// The part of the stop's notice that names the agents it stopped:
/// "Also stopped 2 background agents: “a”, “b”." (`also`: the turn was
/// stopped too), and those that would not stop.
pub fn notice_part(also: bool, stopped: &[&str], failed: &[(&str, &str)]) -> String {
    let mut out = String::new();
    if !stopped.is_empty() {
        let n = stopped.len();
        let what = if n == 1 { "1 background agent".to_string() } else { format!("{n} background agents") };
        out = format!("{} {what}: {}.", if also { "Also stopped" } else { "Stopped" }, names(stopped));
    }
    for (description, why) in failed {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&format!("Could not stop “{}”: {why}.", shorten(description, DESCRIPTION_MAX)));
    }
    out
}

/// The message that tells Claude which agents the spending stop stopped,
/// to start again those still needed, in Shed's tag. `shown`: the session
/// it goes to (agents of another one say so).
pub fn message(agents: &[StoppedAgent], shown: Option<&str>) -> String {
    let mut body = format!("{HEAD}\n");
    for (i, a) in agents.iter().enumerate() {
        let kind = if a.agent.is_empty() { String::new() } else { format!(" ({})", a.agent) };
        let elsewhere = match (&a.session, shown) {
            (Some(s), Some(shown)) if s != shown => " [it worked for another conversation of this tab]",
            (Some(_), None) => " [it worked for another conversation of this tab]",
            _ => "",
        };
        body.push_str(&format!("\n{}. {}{kind}{elsewhere} — {}", i + 1, shorten(&a.description, DESCRIPTION_MAX), shorten(&a.prompt, PROMPT_MAX)));
    }
    body.push_str("\n\nThe limit has let go. Start again those still needed (each starts over: what it had not handed back is lost), and carry on.");
    format!("<{TAG}>\n{body}\n</{TAG}>")
}

/// The line the conversation shows for a message of Shed's (`inner`: what
/// its tag holds).
pub fn note_title(inner: &str) -> String {
    if inner.trim_start().starts_with(HEAD) {
        let n = inner.lines().filter(|l| l.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))).count();
        let what = if n == 1 { "the background agent".to_string() } else { format!("the {n} background agents") };
        format!("Sent by Shed: start again {what} the spending limit stopped")
    } else {
        format!("Sent by Shed: {}", crate::notes::first_line(inner, 100))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(description: &str, agent: &str, prompt: &str) -> StoppedAgent {
        StoppedAgent { task: format!("t-{description}"), description: description.into(), agent: agent.into(), prompt: prompt.into(), session: None }
    }

    #[test]
    fn shortening_keeps_words_and_one_line() {
        assert_eq!(shorten("  check\n\tCI  ", 60), "check CI");
        let long = "word ".repeat(100);
        let short = shorten(&long, 30);
        assert!(short.ends_with("word…") && short.chars().count() <= 31, "{short}");
        // One long word: cut where it must be.
        let one = "x".repeat(50);
        assert_eq!(shorten(&one, 10), format!("{}…", "x".repeat(10)));
        // A word ending far back is not worth it.
        assert_eq!(shorten("a bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", 20), format!("a {}…", "b".repeat(18)));
    }

    #[test]
    fn the_notice_names_the_agents() {
        assert_eq!(
            notice_part(true, &["find where tabs are counted", "check CI"], &[]),
            "Also stopped 2 background agents: “find where tabs are counted”, “check CI”."
        );
        assert_eq!(notice_part(false, &["check CI"], &[]), "Stopped 1 background agent: “check CI”.");
        assert_eq!(notice_part(true, &["a"], &[("b", "no such task")]), "Also stopped 1 background agent: “a”. Could not stop “b”: no such task.");
        assert_eq!(notice_part(true, &[], &[]), "");
        let long = "a description that goes on and on well past what a notice can show of it";
        assert!(names(&[long]).ends_with("…”"));
    }

    #[test]
    fn the_message_lists_every_agent_with_its_prompt() {
        let long_prompt = format!("Search the code for where tabs are counted.\n\n{}", "Look everywhere carefully. ".repeat(30));
        let mut away = agent("check CI", "", "Look at the last CI run");
        away.session = Some("s-away".into());
        let m = message(&[agent("find where tabs are counted", "Explore", &long_prompt), away], Some("s-shown"));
        assert!(m.starts_with("<shed-note>\nShed stopped these background agents when your spending limit was reached:\n\n1. find where tabs are counted (Explore) — Search the code"), "{m}");
        assert!(m.contains("\n2. check CI [it worked for another conversation of this tab] — Look at the last CI run\n"), "{m}");
        assert!(m.trim_end().ends_with("and carry on.\n</shed-note>"), "{m}");
        let first = m.lines().find(|l| l.starts_with("1. ")).unwrap();
        assert!(first.ends_with('…') && first.chars().count() < PROMPT_MAX + 60, "the prompt is shortened: {first}");
        // Read back as Shed's note, never the user's words.
        let read = crate::notes::read_user_text(&m);
        assert!(read.prompt.is_empty() && read.shed.len() == 1);
        assert_eq!(note_title(&read.shed[0]), "Sent by Shed: start again the 2 background agents the spending limit stopped");
        let one = crate::notes::read_user_text(&message(&[agent("a", "", "p")], None));
        assert_eq!(note_title(&one.shed[0]), "Sent by Shed: start again the background agent the spending limit stopped");
    }
}
