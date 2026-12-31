//! `cdst` tone integration via `cgs-tone`, plus workbook heading/note formatting helpers.

use std::collections::{BTreeMap, BTreeSet};

use cgs::descriptions::{EntryView, MadeNotFollowed, Uses};
use cgs_tone::{ExampleWordsRef, FieldInput, Frequency, HeadingCase, Tone, ToneSetting, WordSwap};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Resolved `cdst` tone guidance carried into `WorkbookPlan` and `x.tone.*` checks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToneGuidance {
    pub entry: Option<String>,
    pub character: Vec<String>,
    pub signature: Option<String>,
    pub never: Vec<String>,
    pub language_tag: Option<String>,
    pub prefer_words: Vec<WordSwap>,
    pub heading_case: Option<String>,
    pub exclamation_marks: Option<String>,
    pub emoji: Option<String>,
    pub words: Vec<String>,
    #[serde(skip)]
    pub spec: Tone,
}

impl ToneGuidance {
    /// Renders `cdst` prompt instructions through `cgs_tone::Tone::write_instructions`.
    pub fn write_instructions(&self, out: &mut String) {
        self.spec.write_instructions(out);
    }

    /// Apply `prefer-words` case-insensitively on word boundaries when structured swaps are set.
    pub fn apply_word_swaps(&self, text: &str) -> String {
        let Some(ToneSetting::Value(swaps)) = &self.spec.prefer_words else {
            return text.to_owned();
        };
        if swaps.is_empty() || text.is_empty() {
            return text.to_owned();
        }
        let mut out = text.to_owned();
        for swap in swaps {
            out = replace_token_ci(&out, &swap.avoid, &swap.prefer);
        }
        out
    }

    /// Format a generated heading only when structured `prefer-words`, `heading-case`,
    /// `exclamation-marks`, or `emoji` values are active in `self.spec`.
    pub fn format_heading(&self, raw: &str) -> String {
        let swapped = self.apply_word_swaps(raw);
        let cased = match &self.spec.heading_case {
            Some(ToneSetting::Value(HeadingCase::Upper)) => swapped.to_uppercase(),
            Some(ToneSetting::Value(HeadingCase::TitleAp)) => {
                to_title_case(&swapped, &AP_MINOR, true)
            }
            Some(ToneSetting::Value(HeadingCase::TitleChicago)) => {
                to_title_case(&swapped, &CHICAGO_MINOR, false)
            }
            Some(ToneSetting::Value(HeadingCase::Sentence)) => to_sentence_case(&swapped),
            None
            | Some(ToneSetting::Example(_))
            | Some(ToneSetting::Value(HeadingCase::Custom(_))) => swapped,
        };
        self.sanitize_marks(&cased)
    }

    /// Apply structured `prefer-words`, `exclamation-marks`, and `emoji` rules to generated prose.
    pub fn format_note(&self, raw: &str) -> String {
        let swapped = self.apply_word_swaps(raw);
        self.sanitize_marks(&swapped)
    }

    fn sanitize_marks(&self, text: &str) -> String {
        let s = match &self.spec.exclamation_marks {
            Some(ToneSetting::Value(Frequency::Never)) => replace_prose_bangs(text, false),
            Some(ToneSetting::Value(Frequency::Rare)) => replace_prose_bangs(text, true),
            None | Some(ToneSetting::Value(Frequency::Free)) | Some(ToneSetting::Example(_)) => {
                text.to_owned()
            }
        };
        match &self.spec.emoji {
            Some(ToneSetting::Value(Frequency::Never)) => filter_emoji_clusters(&s, 0),
            Some(ToneSetting::Value(Frequency::Rare)) => filter_emoji_clusters(&s, 1),
            None | Some(ToneSetting::Value(Frequency::Free)) | Some(ToneSetting::Example(_)) => s,
        }
    }
}

pub fn resolve_tone(
    entries: &BTreeMap<String, EntryView>,
    uses: Option<&Uses>,
    order_language: Option<&str>,
    used_fields: &mut BTreeMap<String, Vec<String>>,
    not_followed: &mut Vec<MadeNotFollowed>,
) -> ToneGuidance {
    let mut out = ToneGuidance::default();
    let Some(entry) = entries.get("tone") else {
        return out;
    };
    let cat = entry.category.as_str();
    out.entry = Some(entry.resolved.clone());
    for w in &entry.words {
        if !w.text.trim().is_empty() {
            out.words.push(w.text.clone());
        }
    }

    let followed_tone = uses.and_then(|u| u.category.get("tone"));
    let read = cgs_tone::Tone::read(
        entry
            .fields
            .iter()
            .filter(|f| followed_tone.is_some_and(|m| m.contains_key(f.id.as_str())))
            .map(|f| FieldInput {
                id: &f.id,
                value: f.value.as_ref(),
                example: f.example.as_ref().map(|ex| ExampleWordsRef {
                    id: &ex.id,
                    level: &ex.level,
                    note: &ex.note,
                }),
            }),
    );

    let mut used_set: BTreeSet<String> = read.used_fields.into_iter().collect();
    for nf in read.not_followed {
        not_followed.push(MadeNotFollowed {
            category: cat.to_owned(),
            field: nf.field,
            value: nf.value,
            reason: nf.reason,
        });
    }

    let mut spec = read.tone;
    if let Some(ToneSetting::Value(HeadingCase::Custom(raw))) = &spec.heading_case {
        let bad = raw.clone();
        used_set.remove("heading-case");
        spec.heading_case = None;
        not_followed.push(MadeNotFollowed {
            category: cat.to_owned(),
            field: "heading-case".to_owned(),
            value: Value::String(bad),
            reason: "expected one of sentence, title-ap, title-chicago, upper".to_owned(),
        });
    }

    // `order.language` always wins over derived `tone.language-tag`; report it in `not_followed`.
    if order_language.is_some() && spec.language_tag.is_some() {
        used_set.remove("language-tag");
        let overridden_val = match spec.language_tag.take() {
            Some(ToneSetting::Value(tag)) => Value::String(tag),
            Some(ToneSetting::Example(ex)) => Value::String(ex.id),
            None => Value::Null,
        };
        not_followed.push(MadeNotFollowed {
            category: cat.to_owned(),
            field: "language-tag".to_owned(),
            value: overridden_val,
            reason: "overridden by order.language".to_owned(),
        });
    }

    if let Some(s) = &spec.character {
        match s {
            ToneSetting::Value(v) => out.character = v.clone(),
            ToneSetting::Example(ex) => out.character = vec![format!("example:{}", ex.id)],
        }
    }
    if let Some(s) = &spec.signature {
        out.signature = match s {
            ToneSetting::Value(v) => Some(v.clone()),
            ToneSetting::Example(ex) => Some(ex.note.clone()),
        };
    }
    if let Some(ToneSetting::Value(v)) = &spec.never {
        out.never = v.clone();
    }
    if let Some(ToneSetting::Value(v)) = &spec.language_tag {
        out.language_tag = Some(v.clone());
    }
    if let Some(ToneSetting::Value(v)) = &spec.prefer_words {
        out.prefer_words = v.clone();
    }
    if let Some(ToneSetting::Value(v)) = &spec.heading_case {
        out.heading_case = Some(v.label().to_owned());
    }
    if let Some(ToneSetting::Value(v)) = &spec.exclamation_marks {
        out.exclamation_marks = Some(v.label().to_owned());
    }
    if let Some(ToneSetting::Value(v)) = &spec.emoji {
        out.emoji = Some(v.label().to_owned());
    }

    out.spec = spec;
    if !used_set.is_empty() {
        used_fields.insert(cat.to_owned(), used_set.into_iter().collect());
    }
    out
}

fn replace_token_ci(input: &str, avoid: &str, prefer: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        if input[i..].len() >= avoid.len()
            && input[i..].is_char_boundary(avoid.len())
            && input[i..i + avoid.len()].eq_ignore_ascii_case(avoid)
        {
            let prev_ok = i == 0
                || !input[..i]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric);
            let after_i = i + avoid.len();
            let next_ok = after_i == input.len()
                || !input[after_i..]
                    .chars()
                    .next()
                    .is_some_and(char::is_alphanumeric);
            if prev_ok && next_ok {
                let matched = &input[i..after_i];
                if matched == prefer {
                    out.push_str(matched);
                } else {
                    out.push_str(prefer);
                }
                i = after_i;
                continue;
            }
        }
        let ch = input[i..].chars().next().expect("non-empty");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

const AP_MINOR: [&str; 20] = [
    "a", "an", "and", "as", "at", "but", "by", "for", "in", "nor", "of", "on", "or", "per", "so",
    "the", "to", "up", "via", "yet",
];

const CHICAGO_MINOR: [&str; 28] = [
    "a", "an", "and", "as", "at", "but", "by", "for", "from", "in", "into", "near", "nor", "of",
    "off", "on", "onto", "or", "over", "per", "so", "the", "through", "to", "under", "up", "upon",
    "with",
];

fn to_sentence_case(s: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    let mut out = Vec::with_capacity(words.len());
    for (idx, w) in words.iter().enumerate() {
        if idx == 0 {
            out.push(capitalize_first(w));
        } else {
            out.push((*w).to_owned());
        }
    }
    out.join(" ")
}

fn to_title_case(s: &str, minor: &[&str], short_only: bool) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    let last = words.len().saturating_sub(1);
    let mut out = Vec::with_capacity(words.len());
    let mut after_sep = false;
    for (idx, w) in words.iter().enumerate() {
        let trimmed = w.trim_matches(|c: char| !c.is_alphanumeric());
        let has_alpha = trimmed.chars().any(char::is_alphabetic);
        let ends_sep = w.trim_end().ends_with([':', '—', '–']);
        let is_edge = idx == 0 || idx == last || after_sep;
        if has_alpha {
            let lower = trimmed.to_ascii_lowercase();
            let in_minor = minor.contains(&lower.as_str());
            let is_minor = !is_edge && in_minor && (!short_only || trimmed.len() < 4);
            if is_minor {
                out.push(lowercase_alpha(w));
            } else {
                out.push(capitalize_first(w));
            }
            after_sep = ends_sep;
        } else {
            out.push((*w).to_owned());
            if w.contains([':', '—', '–']) {
                after_sep = true;
            }
        }
    }
    out.join(" ")
}

fn lowercase_alpha(w: &str) -> String {
    w.chars().flat_map(char::to_lowercase).collect()
}

fn capitalize_first(w: &str) -> String {
    let mut out = String::with_capacity(w.len());
    let mut done = false;
    for ch in w.chars() {
        if !done && ch.is_alphabetic() {
            for up in ch.to_uppercase() {
                out.push(up);
            }
            done = true;
        } else {
            out.push(ch);
        }
    }
    out
}

fn is_regional_indicator(c: char) -> bool {
    matches!(c as u32, 0x1F1E6..=0x1F1FF)
}

fn is_always_emoji(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x1F300..=0x1FAFF
            | 0x231A..=0x231B
            | 0x23E9..=0x23EC
            | 0x23F0
            | 0x23F3
            | 0x25FD..=0x25FE
            | 0x2614..=0x2615
            | 0x2648..=0x2653
            | 0x267F
            | 0x2693
            | 0x26A1
            | 0x26AA..=0x26AB
            | 0x26BD..=0x26BE
            | 0x26C4..=0x26C5
            | 0x26CE
            | 0x26D4
            | 0x26EA
            | 0x26F2..=0x26F3
            | 0x26F5
            | 0x26FA
            | 0x26FD
            | 0x2705
            | 0x270A..=0x270B
            | 0x2728
            | 0x274C
            | 0x274E
            | 0x2753..=0x2755
            | 0x2757
            | 0x2795..=0x2797
            | 0x27B0
            | 0x27BF
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
    )
}

fn is_emoji_with_vs16(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x2600..=0x27BF
            | 0x2300..=0x23FF
            | 0x2B00..=0x2BFF
            | 0x203C
            | 0x2049
            | 0x2122
            | 0x2139
            | 0x2194..=0x21AA
            | 0x24C2
            | 0x25AA..=0x25AB
            | 0x25B6
            | 0x25C0
            | 0x25FB..=0x25FE
            | 0x2934..=0x2935
            | 0x3030
            | 0x303D
            | 0x3297
            | 0x3299
    )
}

fn consume_emoji_cluster(chars: &[char], start: usize) -> Option<usize> {
    let c0 = *chars.get(start)?;
    if is_regional_indicator(c0)
        && chars
            .get(start + 1)
            .copied()
            .is_some_and(is_regional_indicator)
    {
        return Some(2);
    }
    if matches!(c0, '0'..='9' | '#' | '*') {
        if chars.get(start + 1) == Some(&'\u{20E3}') {
            return Some(2);
        }
        if chars.get(start + 1) == Some(&'\u{FE0F}') && chars.get(start + 2) == Some(&'\u{20E3}') {
            return Some(3);
        }
    }
    let is_start = is_always_emoji(c0)
        || (is_emoji_with_vs16(c0) && chars.get(start + 1) == Some(&'\u{FE0F}'));
    if !is_start {
        return None;
    }
    let mut i = start + 1;
    while i < chars.len() {
        if matches!(chars[i], '\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}') {
            i += 1;
        } else if chars[i] == '\u{200D}' && i + 1 < chars.len() {
            i += 2;
        } else {
            break;
        }
    }
    Some(i - start)
}

fn filter_emoji_clusters(text: &str, max_clusters: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut kept = 0;
    while i < chars.len() {
        if let Some(clen) = consume_emoji_cluster(&chars, i) {
            if kept < max_clusters {
                out.extend(&chars[i..i + clen]);
                kept += 1;
            }
            i += clen;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn replace_prose_bangs(text: &str, keep_first: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut kept = false;
    for (idx, ch) in text.char_indices() {
        if ch == '!' {
            if is_sheet_cell_bang(text, idx) {
                out.push('!');
            } else if keep_first && !kept {
                kept = true;
                out.push('!');
            } else {
                out.push('.');
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn is_sheet_cell_bang(text: &str, bang_idx: usize) -> bool {
    let before = &text[..bang_idx];
    let has_sheet_token = before
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '\'');
    if !has_sheet_token {
        return false;
    }
    let after = &text[bang_idx + 1..];
    let mut chars = after.chars().peekable();
    if chars.peek() == Some(&'$') {
        chars.next();
    }
    let mut col_len = 0usize;
    while chars.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
        chars.next();
        col_len += 1;
    }
    if !(1..=3).contains(&col_len) {
        return false;
    }
    if chars.peek() == Some(&'$') {
        chars.next();
    }
    let mut digits = 0usize;
    while chars.peek().is_some_and(|c| c.is_ascii_digit()) {
        chars.next();
        digits += 1;
    }
    digits > 0
}
