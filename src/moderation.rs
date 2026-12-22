use std::collections::HashSet;

pub const MAX_BLOCKED_WORDS: usize = 500;
pub const MAX_BLOCKED_WORDS_BYTES: usize = 20_000;
const MIN_SUBSTRING_LEN: usize = 4;

fn fold_char(ch: char) -> char {
    match ch {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' | '4' | '@' => 'a',
        'é' | 'è' | 'ê' | 'ë' | '3' => 'e',
        'í' | 'ì' | 'î' | 'ï' | '1' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | '0' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        '5' | '$' => 's',
        '7' => 't',
        _ => ch,
    }
}

fn is_zero_width(ch: char) -> bool {
    matches!(ch, '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}')
}

fn normalize_word_chars(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().filter(|c| !is_zero_width(*c)).collect();
    let mut out = String::with_capacity(raw.len());
    for (idx, &ch) in chars.iter().enumerate() {
        // Fold '!' -> 'i' only when sandwiched between letters/digits (e.g. "sh!t"),
        // never when used as trailing sentence punctuation (e.g. "merda!").
        if ch == '!' {
            let prev_alnum = idx > 0 && chars[idx - 1].is_alphanumeric();
            let next_alnum = idx + 1 < chars.len() && chars[idx + 1].is_alphanumeric();
            out.push(if prev_alnum && next_alnum { 'i' } else { '!' });
            continue;
        }
        for lc in ch.to_lowercase() {
            out.push(fold_char(lc));
        }
    }
    out
}

fn collapse_repeats(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev: Option<char> = None;
    for ch in s.chars() {
        if prev != Some(ch) {
            out.push(ch);
            prev = Some(ch);
        }
    }
    out
}

fn tokenize(raw: &str) -> Vec<String> {
    let normalized = normalize_word_chars(raw);
    let mut tokens = Vec::new();
    let mut buf = String::new();
    for ch in normalized.chars() {
        if ch.is_alphanumeric() {
            buf.push(ch);
        } else if !buf.is_empty() {
            tokens.push(std::mem::take(&mut buf));
        }
    }
    if !buf.is_empty() {
        tokens.push(buf);
    }
    tokens
}

/// Normalizes a newline- or comma-separated list entered by an admin.
pub fn normalize_blocked_words_list(raw: &str) -> String {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for piece in raw.split([',', '\n', '\r']) {
        let cleaned = piece
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if cleaned.is_empty() {
            continue;
        }
        let truncated: String = cleaned.chars().take(64).collect();
        if seen.insert(truncated.clone()) {
            out.push(truncated);
        }
        if out.len() >= MAX_BLOCKED_WORDS {
            break;
        }
    }
    out.join("\n")
}

pub fn count_blocked_words(raw: &str) -> usize {
    raw.lines().filter(|l| !l.trim().is_empty()).count()
}

fn parse_blocked_phrases(raw: &str) -> Vec<Vec<String>> {
    raw.lines()
        .map(tokenize)
        .filter(|toks| !toks.is_empty())
        .collect()
}

fn token_matches(candidate: &str, term: &str) -> bool {
    if candidate == term {
        return true;
    }
    term.chars().count() >= MIN_SUBSTRING_LEN
        && collapse_repeats(candidate) == collapse_repeats(term)
}

fn contains_phrase(tokens: &[String], phrase: &[String]) -> bool {
    let n = phrase.len();
    if n == 0 || tokens.len() < n {
        return false;
    }
    tokens.windows(n).any(|win| {
        win.iter()
            .zip(phrase.iter())
            .all(|(a, b)| token_matches(a, b))
    })
}

fn check_spaced_evasion(tokens: &[String], phrase: &[String]) -> bool {
    // Collapse runs of 3+ consecutive single-character tokens (e.g. "p o r r a", "f.d.p")
    let joined_target = phrase.concat();
    if joined_target.chars().count() < 3 {
        return false;
    }
    let mut run = String::new();
    let mut run_len = 0usize;
    for tok in tokens {
        if tok.chars().count() == 1 {
            run.push_str(tok);
            run_len += 1;
        } else {
            if run_len >= 3 && token_matches(&run, &joined_target) {
                return true;
            }
            run.clear();
            run_len = 0;
        }
    }
    run_len >= 3 && token_matches(&run, &joined_target)
}

/// Checks free-form user text (comments, bio, title, description, tags, changelog)
/// using token/word boundaries to avoid false positives inside innocent words.
pub fn contains_blocked_word_text(text: &str, enabled: bool, raw_list: &str) -> bool {
    if !enabled || text.trim().is_empty() || raw_list.trim().is_empty() {
        return false;
    }
    let tokens = tokenize(text);
    if tokens.is_empty() {
        return false;
    }
    let phrases = parse_blocked_phrases(raw_list);
    for phrase in &phrases {
        if contains_phrase(&tokens, phrase) || check_spaced_evasion(&tokens, phrase) {
            return true;
        }
    }
    false
}

/// Checks compact identifiers such as usernames (where words may be glued together
/// or separated by digits, `_`, or `-`).
pub fn contains_blocked_word_identifier(identifier: &str, enabled: bool, raw_list: &str) -> bool {
    if !enabled || identifier.trim().is_empty() || raw_list.trim().is_empty() {
        return false;
    }
    let tokens = tokenize(identifier);
    let compact: String = normalize_word_chars(identifier)
        .chars()
        .filter(|ch| ch.is_alphabetic())
        .collect();
    let compact_collapsed = collapse_repeats(&compact);

    let phrases = parse_blocked_phrases(raw_list);
    for phrase in &phrases {
        if contains_phrase(&tokens, phrase) {
            return true;
        }
        let joined = phrase.concat();
        if joined.chars().count() >= MIN_SUBSTRING_LEN {
            let joined_collapsed = collapse_repeats(&joined);
            if compact.contains(&joined) || compact_collapsed.contains(&joined_collapsed) {
                return true;
            }
        }
    }
    false
}

pub fn blocked_field_message(field_label: &str) -> String {
    format!("O campo \"{field_label}\" contém termo não permitido pelas regras da instância.")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_LIST: &str =
        "porra\ncaralho\nmerda\nfdp\nfilho da puta\nfuck\nasshole\nshit\nbosta";

    #[test]
    fn blocks_exact_accented_and_leetspeak_in_text() {
        assert!(contains_blocked_word_text(
            "Que porra é essa",
            true,
            SAMPLE_LIST
        ));
        assert!(contains_blocked_word_text("CÁRALHO!", true, SAMPLE_LIST));
        assert!(contains_blocked_word_text("p0rr4 total", true, SAMPLE_LIST));
        assert!(contains_blocked_word_text("pooorrrraaa", true, SAMPLE_LIST));
        assert!(contains_blocked_word_text("Que merda!", true, SAMPLE_LIST));
        assert!(contains_blocked_word_text("sh!t", true, SAMPLE_LIST));
        assert!(contains_blocked_word_text("seu f.d.p", true, SAMPLE_LIST));
        assert!(!contains_blocked_word_text("seu f.d.p", false, SAMPLE_LIST));
        assert!(contains_blocked_word_text("p o r r a", true, SAMPLE_LIST));
        assert!(contains_blocked_word_text("p.o.r.r.a", true, SAMPLE_LIST));
        assert!(contains_blocked_word_text(
            "você é um filho da puta",
            true,
            SAMPLE_LIST
        ));
        assert!(contains_blocked_word_text(
            "s\u{200B}h\u{200B}i\u{200B}t",
            true,
            SAMPLE_LIST
        ));
    }

    #[test]
    fn avoids_false_positives_in_text() {
        assert!(!contains_blocked_word_text(
            "assassin creed save 100%",
            true,
            SAMPLE_LIST
        ));
        assert!(!contains_blocked_word_text(
            "classic password backup",
            true,
            SAMPLE_LIST
        ));
        assert!(!contains_blocked_word_text(
            "computador novo, save limpo",
            true,
            SAMPLE_LIST
        ));
        assert!(!contains_blocked_word_text(
            "documentos e cocktails",
            true,
            SAMPLE_LIST
        ));
        assert!(!contains_blocked_word_text("afdpz", true, SAMPLE_LIST));
    }

    #[test]
    fn blocks_glued_and_digit_padded_usernames() {
        assert!(contains_blocked_word_identifier(
            "xXporra123Xx",
            true,
            SAMPLE_LIST
        ));
        assert!(contains_blocked_word_identifier(
            "p_o_r_r_a",
            true,
            SAMPLE_LIST
        ));
        assert!(contains_blocked_word_identifier(
            "fdp_master",
            true,
            SAMPLE_LIST
        ));
        assert!(contains_blocked_word_identifier(
            "sh1t_player",
            true,
            SAMPLE_LIST
        ));
        assert!(!contains_blocked_word_identifier(
            "player_one",
            true,
            SAMPLE_LIST
        ));
        assert!(!contains_blocked_word_identifier(
            "assassin_br",
            true,
            SAMPLE_LIST
        ));
        assert!(!contains_blocked_word_identifier(
            "afdpz_gamer",
            true,
            SAMPLE_LIST
        ));
    }

    #[test]
    fn respects_disabled_toggle_and_normalizes_admin_list() {
        assert!(!contains_blocked_word_text("porra", false, SAMPLE_LIST));
        assert!(!contains_blocked_word_identifier(
            "porra",
            false,
            SAMPLE_LIST
        ));
        assert_eq!(
            normalize_blocked_words_list("  Porra, MERDA\n\nporra\r\nFilho   da   Puta , "),
            "porra\nmerda\nfilho da puta"
        );
        assert_eq!(count_blocked_words("a\n\nb\nc"), 3);
    }

    #[test]
    fn error_message_does_not_echo_term() {
        let msg = blocked_field_message("Comentário");
        assert!(msg.contains("Comentário"));
        assert!(!msg.contains("porra"));
    }
}
