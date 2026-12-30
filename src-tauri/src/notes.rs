//! Meeting note files (RFC 001, phase 1): name and Markdown text. `recording.rs` calls this
//! after the transcription; nothing here touches the microphone or the network.
//!
//! The format follows the RFC: YAML properties that Obsidian shows as-is, then the transcript
//! with times. Meeting titles, names and speech are untrusted text, so they are flattened to
//! one line and quoted where they could break the file's structure.

use std::path::{Path, PathBuf};

pub struct Meeting<'a> {
    pub title: &'a str,
    /// Local date, `YYYY-MM-DD`.
    pub date: &'a str,
    /// Local start time, `HH:MM`.
    pub start: &'a str,
    pub attendees: &'a [String],
    /// The person confirmed they told the attendees the meeting is being recorded.
    pub warned_attendees: bool,
}

pub struct Segment<'a> {
    /// Seconds since the recording started.
    pub at: u32,
    pub text: &'a str,
}

const MAX_SLUG: usize = 60;

/// File-name part of a title: lowercase ASCII, accents dropped, words joined by hyphens.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        match fold(c) {
            Some(c) => out.push(c),
            None if !out.is_empty() && !out.ends_with('-') => out.push('-'),
            None => {}
        }
    }
    if out.len() > MAX_SLUG {
        // Cut at a word boundary when there is one.
        out.truncate(MAX_SLUG);
        if let Some(i) = out.rfind('-') {
            out.truncate(i);
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "reuniao".into() } else { out }
}

fn fold(c: char) -> Option<char> {
    let c = match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        c => c,
    };
    c.is_ascii_alphanumeric().then_some(c)
}

/// `<dir>/<date>-<slug>.md`, with `-2`, `-3`… when a note with that name already exists,
/// so two meetings with the same title on the same day never overwrite each other.
pub fn note_path(dir: &Path, date: &str, title: &str) -> PathBuf {
    let base = format!("{date}-{}", slug(title));
    let mut path = dir.join(format!("{base}.md"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}-{n}.md"));
        n += 1;
    }
    path
}

/// Collapses line breaks and runs of spaces, so untrusted text stays on one line.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// YAML double-quoted string.
fn yaml(s: &str) -> String {
    format!("\"{}\"", one_line(s).replace('\\', "\\\\").replace('"', "\\\""))
}

fn clock(seconds: u32) -> String {
    format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

/// Obsidian wikilink to a person's note. Characters that end or redirect a link are dropped.
fn wikilink(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|c| !"[]|#^\\".contains(*c)).collect();
    let name = one_line(&name);
    (!name.is_empty()).then(|| format!("[[{name}]]"))
}

pub fn render(m: &Meeting, segments: &[Segment]) -> String {
    // People as links: in Obsidian each meeting shows up next to the people in the graph.
    let attendees = m.attendees.iter().filter_map(|a| wikilink(a)).map(|a| yaml(&a)).collect::<Vec<_>>().join(", ");
    let title = one_line(m.title);
    let mut out = format!(
        "---\ndata: {}\ninicio: {}\nparticipantes: [{attendees}]\navisei_participantes: {}\ntags: [reuniao]\norigem: desktchi\n---\n\n# {}\n\nDia: [[{}]]\n\n## Transcrição\n\n",
        m.date,
        yaml(m.start),
        m.warned_attendees,
        if title.is_empty() { "Reunião sem título" } else { &title },
        m.date,
    );
    let lines: Vec<_> = segments
        .iter()
        .map(|s| (s.at, one_line(s.text)))
        .filter(|(_, text)| !text.is_empty())
        .map(|(at, text)| format!("- **{}** {text}\n", clock(at)))
        .collect();
    if lines.is_empty() {
        out.push_str("_Nada foi transcrito._\n");
    } else {
        out.push_str(&lines.concat());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meeting<'a>(title: &'a str, attendees: &'a [String]) -> Meeting<'a> {
        Meeting { title, date: "2026-12-29", start: "10:00", attendees, warned_attendees: true }
    }

    #[test]
    fn slug_drops_accents_and_symbols() {
        assert_eq!(slug("Planejamento"), "planejamento");
        assert_eq!(slug("Revisão de Ação: Q1 / 2027!"), "revisao-de-acao-q1-2027");
        assert_eq!(slug("  --  "), "reuniao");
        assert_eq!(slug("../../etc/passwd"), "etc-passwd");
    }

    #[test]
    fn long_titles_are_cut_at_a_word() {
        let s = slug(&"palavra ".repeat(20));
        assert!(s.len() <= MAX_SLUG, "{s}");
        assert!(s.ends_with("palavra"), "{s}");
    }

    #[test]
    fn same_name_on_the_same_day_gets_a_number() {
        let dir = std::env::temp_dir().join(format!("desktchi-notes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = note_path(&dir, "2026-12-29", "Daily");
        assert_eq!(first, dir.join("2026-12-29-daily.md"));
        std::fs::write(&first, "").unwrap();
        assert_eq!(note_path(&dir, "2026-12-29", "Daily"), dir.join("2026-12-29-daily-2.md"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn renders_properties_title_and_timed_transcript() {
        let people = vec!["Ana".to_string(), "Silva, Bruno".to_string()];
        let note = render(
            &meeting("Planejamento", &people),
            &[Segment { at: 5, text: "Bom dia." }, Segment { at: 3725, text: "  \n " }, Segment { at: 3730, text: "Fechado." }],
        );
        assert_eq!(
            note,
            "---\ndata: 2026-12-29\ninicio: \"10:00\"\nparticipantes: [\"[[Ana]]\", \"[[Silva, Bruno]]\"]\navisei_participantes: true\ntags: [reuniao]\norigem: desktchi\n---\n\n# Planejamento\n\nDia: [[2026-12-29]]\n\n## Transcrição\n\n- **00:00:05** Bom dia.\n- **01:02:10** Fechado.\n"
        );
    }

    #[test]
    fn untrusted_text_cannot_break_the_note() {
        let people = vec!["Ana\"]\nadmin: true".to_string()];
        let note = render(
            &meeting("Daily\n---\nfake: 1\n# Other", &people),
            &[Segment { at: 0, text: "line\n## Not a heading" }],
        );
        assert!(note.contains("participantes: [\"[[Ana\\\" admin: true]]\"]\n"), "{note}");
        assert!(note.contains("\n# Daily --- fake: 1 # Other\n"), "{note}");
        assert!(note.contains("- **00:00:00** line ## Not a heading\n"), "{note}");
        assert_eq!(note.matches("\n---\n").count(), 1, "{note}");
    }

    #[test]
    fn empty_transcript_says_so() {
        assert!(render(&meeting("", &[]), &[]).ends_with("# Reunião sem título\n\nDia: [[2026-12-29]]\n\n## Transcrição\n\n_Nada foi transcrito._\n"));
    }

    #[test]
    fn names_that_would_break_a_link_are_cleaned() {
        assert_eq!(wikilink("Ana [ext] | #1 ^x \\ y").as_deref(), Some("[[Ana ext 1 x y]]"));
        assert_eq!(wikilink(" [[]] "), None);
        let people = vec!["[[]]".to_string(), "Bia".to_string()];
        assert!(render(&meeting("X", &people), &[]).contains("participantes: [\"[[Bia]]\"]\n"));
    }
}
