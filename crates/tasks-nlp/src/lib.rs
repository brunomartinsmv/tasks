use chrono::{Datelike, Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use tasks_core::{
    DomainResult, Priority, RecurrenceRule, ScheduleState, Task, TaskStore, TimeBlock,
    recurrence::clamped_month_date,
};

const MAX_RELATIVE_DAYS: i64 = 3650;
const MAX_INTERVAL_WEEKS: u16 = 520;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenKind {
    PlannedDate,
    TimeBlock,
    Deadline,
    Recurrence,
    Priority,
    Project,
    Section,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenSpan {
    /// UTF-8 byte offsets in the original input
    pub start: usize,
    pub end: usize,
    /// UTF-16 code unit offsets for exact slicing in JS/TS frontends
    pub utf16_start: usize,
    pub utf16_end: usize,
    pub kind: TokenKind,
    pub raw: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedInput {
    pub raw: String,
    pub clean_title: String,
    pub planned_date: Option<NaiveDate>,
    pub time_block: Option<TimeBlock>,
    pub deadline: Option<NaiveDate>,
    pub recurrence: Option<RecurrenceRule>,
    pub priority: Option<Priority>,
    pub project_path: Option<Vec<String>>,
    pub section_name: Option<String>,
    pub tags: Vec<String>,
    pub spans: Vec<TokenSpan>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickAddDefaults {
    #[serde(default)]
    pub create_missing_projects: bool,
    pub default_schedule_state: Option<ScheduleState>,
    pub default_planned_date: Option<NaiveDate>,
    pub default_project_id: Option<String>,
    pub default_area_id: Option<String>,
    pub default_section_id: Option<String>,
    pub default_priority: Option<Priority>,
}

pub fn quick_add_parsed(
    store: &TaskStore,
    raw_text: &str,
    parsed: &ParsedInput,
    defaults: QuickAddDefaults,
) -> DomainResult<Task> {
    let title = if parsed.clean_title.trim().is_empty() {
        raw_text.trim().to_string()
    } else {
        parsed.clean_title.clone()
    };
    let planned_date = parsed.planned_date.or(defaults.default_planned_date);
    let schedule_state = if planned_date.is_some() {
        Some(ScheduleState::Scheduled)
    } else {
        defaults.default_schedule_state
    };

    store.quick_add_resolved(
        title,
        parsed
            .priority
            .or(defaults.default_priority)
            .unwrap_or(Priority::P4),
        schedule_state,
        planned_date,
        parsed.time_block,
        parsed.deadline,
        parsed.recurrence.clone(),
        parsed.project_path.as_deref(),
        parsed.section_name.as_deref(),
        defaults.create_missing_projects,
        defaults.default_project_id,
        defaults.default_area_id,
        defaults.default_section_id,
        parsed.tags.clone(),
    )
}

#[derive(Debug, Clone)]
struct Word<'a> {
    start: usize,
    end: usize,
    text: &'a str,
}

pub fn parse(input: &str, today: NaiveDate) -> ParsedInput {
    parse_with_ignored_raws(input, today, &[])
}

pub fn parse_with_ignored_raws(
    input: &str,
    today: NaiveDate,
    ignored_raws: &[String],
) -> ParsedInput {
    let words = tokenize(input);
    // `used` blocks words from being re-parsed by later passes (including escaped literal spans).
    // `removed` tracks only words actually converted into structured tokens and stripped from `clean_title`.
    let mut used = vec![false; words.len()];
    let mut removed = vec![false; words.len()];
    let mut spans: Vec<TokenSpan> = Vec::new();

    let mut planned_date: Option<NaiveDate> = None;
    let mut time_block: Option<TimeBlock> = None;
    let mut deadline: Option<NaiveDate> = None;
    let mut recurrence: Option<RecurrenceRule> = None;
    let mut priority: Option<Priority> = None;
    let mut project_path: Option<Vec<String>> = None;
    let mut section_name: Option<String> = None;
    let mut tags: Vec<String> = Vec::new();

    let ignored_lower: Vec<String> = ignored_raws.iter().map(|r| r.to_lowercase()).collect();
    let is_ignored = |byte_start: usize, byte_end: usize| {
        let slice = input[byte_start..byte_end].to_lowercase();
        ignored_lower.iter().any(|r| r == &slice)
    };
    let commit_span = |used: &mut [bool],
                       removed: &mut [bool],
                       spans: &mut Vec<TokenSpan>,
                       start_idx: usize,
                       token_idx: usize,
                       end_idx: usize,
                       kind: TokenKind,
                       label: String|
     -> bool {
        let ignored = is_ignored(words[start_idx].start, words[end_idx].end)
            || (token_idx != start_idx && is_ignored(words[token_idx].start, words[end_idx].end));
        if ignored {
            // Reserve the entire ignored compound span as literal so later passes cannot re-parse sub-tokens.
            for flag in &mut used[start_idx..=end_idx] {
                *flag = true;
            }
            return false;
        }
        for idx in start_idx..=end_idx {
            used[idx] = true;
            removed[idx] = true;
        }
        push_span(
            spans,
            input,
            words[start_idx].start,
            words[end_idx].end,
            kind,
            label,
        );
        true
    };

    // Pass 1: Explicit Deadlines (`prazo ...`, `até ...`, `due ...`, `deadline ...`)
    let mut i = 0;
    while i < words.len() {
        if !used[i] && deadline.is_none() {
            let lower = normalize_word(words[i].text);
            if matches!(lower.as_str(), "prazo" | "ate" | "due" | "deadline")
                && let date_idx = skip_deadline_connectors(&words, &used, i + 1)
                && let Some((date, consumed)) = parse_date_at(&words, &used, date_idx, today, true)
            {
                let end_idx = date_idx + consumed - 1;
                let label = format!("Prazo {}", format_short_date(date, today));
                if commit_span(
                    &mut used,
                    &mut removed,
                    &mut spans,
                    i,
                    i,
                    end_idx,
                    TokenKind::Deadline,
                    label,
                ) {
                    deadline = Some(date);
                }
                i = end_idx + 1;
                continue;
            }
        }
        i += 1;
    }

    // Pass 2: Recurrence rules
    i = 0;
    while i < words.len() {
        if !used[i]
            && recurrence.is_none()
            && let Some((rule, label, consumed)) = parse_recurrence_at(&words, &used, i, today)
        {
            let end_idx = i + consumed - 1;
            if commit_span(
                &mut used,
                &mut removed,
                &mut spans,
                i,
                i,
                end_idx,
                TokenKind::Recurrence,
                label,
            ) {
                recurrence = Some(rule);
            }
            i = end_idx + 1;
            continue;
        }
        i += 1;
    }

    // Pass 3: Priority, Project (#...), Section (/...), Tags (@...)
    for idx in 0..words.len() {
        if used[idx] {
            continue;
        }
        if is_ignored(words[idx].start, words[idx].end) {
            used[idx] = true;
            continue;
        }
        let raw_trimmed = trim_trailing_punct(words[idx].text);
        let lower = raw_trimmed.to_ascii_lowercase();

        if priority.is_none() {
            let parsed_prio = match lower.as_str() {
                "p1" => Some(Priority::P1),
                "p2" => Some(Priority::P2),
                "p3" => Some(Priority::P3),
                "p4" => Some(Priority::P4),
                _ => None,
            };
            if let Some(p) = parsed_prio {
                used[idx] = true;
                removed[idx] = true;
                priority = Some(p);
                push_span(
                    &mut spans,
                    input,
                    words[idx].start,
                    words[idx].end,
                    TokenKind::Priority,
                    p.as_str().to_uppercase(),
                );
                continue;
            }
        }

        if project_path.is_none() && raw_trimmed.starts_with('#') && raw_trimmed.len() > 1 {
            let body = &raw_trimmed[1..];
            let segments: Vec<String> = split_project_segments(body)
                .into_iter()
                .map(|s| trim_trailing_punct(&s).trim().to_string())
                .filter(|s| !s.is_empty())
                .take(2)
                .collect();
            // Require at least one alphabetic character in the first segment so `#42` stays literal!
            if !segments.is_empty() && segments[0].chars().any(char::is_alphabetic) {
                used[idx] = true;
                removed[idx] = true;
                let label = format!("#{}", segments.join("/"));
                project_path = Some(segments);
                push_span(
                    &mut spans,
                    input,
                    words[idx].start,
                    words[idx].end,
                    TokenKind::Project,
                    label,
                );
                continue;
            }
        }

        if section_name.is_none() && raw_trimmed.starts_with('/') && raw_trimmed.len() > 1 {
            let body = &raw_trimmed[1..];
            // Reject Unix paths like `/etc/hosts` that contain another slash.
            if !body.contains('/') {
                let name = trim_trailing_punct(strip_quotes(body)).trim().to_string();
                if !name.is_empty() && name.chars().any(char::is_alphabetic) {
                    used[idx] = true;
                    removed[idx] = true;
                    let label = format!("/{name}");
                    section_name = Some(name);
                    push_span(
                        &mut spans,
                        input,
                        words[idx].start,
                        words[idx].end,
                        TokenKind::Section,
                        label,
                    );
                    continue;
                }
            }
        }

        if raw_trimmed.starts_with('@') && raw_trimmed.len() > 1 {
            let name = trim_trailing_punct(strip_quotes(&raw_trimmed[1..]))
                .trim()
                .to_string();
            if !name.is_empty() {
                used[idx] = true;
                removed[idx] = true;
                let lower_name = name.to_lowercase();
                if !tags.iter().any(|t| t.to_lowercase() == lower_name) {
                    tags.push(name.clone());
                }
                push_span(
                    &mut spans,
                    input,
                    words[idx].start,
                    words[idx].end,
                    TokenKind::Tag,
                    format!("@{name}"),
                );
                continue;
            }
        }
    }

    // Pass 4: Planned dates
    i = 0;
    while i < words.len() {
        if !used[i] && planned_date.is_none() {
            let start_idx = preposition_start(
                &words,
                &used,
                i,
                &["dia", "em", "na", "no", "para", "on", "for"],
            );
            let has_date_prep = start_idx < i;
            if let Some((date, consumed)) = parse_date_at(&words, &used, i, today, has_date_prep) {
                let end_idx = i + consumed - 1;
                let label = format_short_date(date, today);
                if commit_span(
                    &mut used,
                    &mut removed,
                    &mut spans,
                    start_idx,
                    i,
                    end_idx,
                    TokenKind::PlannedDate,
                    label,
                ) {
                    planned_date = Some(date);
                }
                i = end_idx + 1;
                continue;
            }
        }
        i += 1;
    }

    // Pass 5: Time blocks (`14h-16h`, `14:30`, `14h por 90m`, `às 2h`, `2pm 1h`)
    i = 0;
    while i < words.len() {
        if !used[i] && time_block.is_none() {
            let mut start_idx = preposition_start(&words, &used, i, &["as", "a", "at", "das"]);
            let has_time_prep = start_idx < i;
            if let Some((tb, consumed, spoken_range)) =
                parse_time_block_at(&words, &used, i, has_time_prep)
            {
                // `de 14h a 16h`: "de" only belongs to the time when a range follows ("Aula de 2h" is a duration).
                if spoken_range && !has_time_prep {
                    start_idx = preposition_start(&words, &used, i, &["de", "from"]);
                }
                let end_idx = i + consumed - 1;
                let label = format_time_block(tb);
                if commit_span(
                    &mut used,
                    &mut removed,
                    &mut spans,
                    start_idx,
                    i,
                    end_idx,
                    TokenKind::TimeBlock,
                    label,
                ) {
                    time_block = Some(tb);
                }
                i = end_idx + 1;
                continue;
            }
        }
        i += 1;
    }

    // Resolve recurrence first occurrence BEFORE falling back to `today` for standalone time blocks.
    if let Some(ref rule) = recurrence
        && planned_date.is_none()
    {
        planned_date = Some(first_date_for_recurrence(rule, today));
    }

    if time_block.is_some() && planned_date.is_none() {
        planned_date = Some(today);
    }

    spans.sort_by_key(|s| s.start);

    let clean_title = words
        .iter()
        .enumerate()
        .filter(|(idx, _)| !removed[*idx])
        .map(|(_, w)| w.text)
        .collect::<Vec<_>>()
        .join(" ");

    ParsedInput {
        raw: input.to_string(),
        clean_title,
        planned_date,
        time_block,
        deadline,
        recurrence,
        priority,
        project_path,
        section_name,
        tags,
        spans,
    }
}

/// Walks back over up to two free prepositions (`no dia 25/12`) and returns where the expression starts.
fn preposition_start(words: &[Word<'_>], used: &[bool], idx: usize, preps: &[&str]) -> usize {
    let mut start = idx;
    while start > 0
        && idx - start < 2
        && !used[start - 1]
        && preps.contains(&normalize_word(words[start - 1].text).as_str())
    {
        start -= 1;
    }
    start
}

/// Skips connectors between a deadline keyword and its date (`até o dia 15/12`, `due on friday`).
fn skip_deadline_connectors(words: &[Word<'_>], used: &[bool], idx: usize) -> usize {
    let is_word = |i: usize, options: &[&str]| {
        i < words.len()
            && !used[i]
            && options.contains(&normalize_word(words[i].text).as_str())
    };
    if is_word(idx, &["o", "no"]) && is_word(idx + 1, &["dia"]) {
        idx + 2
    } else if is_word(idx, &["dia", "na", "no", "on", "by"]) {
        idx + 1
    } else {
        idx
    }
}

fn tokenize(input: &str) -> Vec<Word<'_>> {
    let mut words = Vec::new();
    let len = input.len();
    let mut i = 0;

    while i < len {
        while i < len && input[i..].chars().next().is_some_and(char::is_whitespace) {
            i += input[i..].chars().next().unwrap().len_utf8();
        }
        if i >= len {
            break;
        }
        let start = i;
        let mut in_quotes = false;
        while i < len {
            let ch = input[i..].chars().next().unwrap();
            if ch == '"' {
                in_quotes = !in_quotes;
                i += 1;
                continue;
            }
            if !in_quotes && ch.is_whitespace() {
                break;
            }
            i += ch.len_utf8();
        }
        words.push(Word {
            start,
            end: i,
            text: &input[start..i],
        });
    }

    words
}

fn trim_trailing_punct(raw: &str) -> &str {
    raw.trim_end_matches([',', '.', ';', ':', '!', '?', ')'])
}

fn push_span(
    spans: &mut Vec<TokenSpan>,
    input: &str,
    start: usize,
    end: usize,
    kind: TokenKind,
    label: String,
) {
    let utf16_start = input[..start].encode_utf16().count();
    let utf16_end = utf16_start + input[start..end].encode_utf16().count();
    spans.push(TokenSpan {
        start,
        end,
        utf16_start,
        utf16_end,
        kind,
        raw: input[start..end].to_string(),
        label,
    });
}

fn strip_quotes(s: &str) -> &str {
    s.trim_matches('"')
}

fn split_project_segments(body: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in body.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '/' if !in_quotes => {
                segments.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        segments.push(current.trim().to_string());
    }
    segments
}

fn normalize_word(raw: &str) -> String {
    trim_trailing_punct(raw)
        .chars()
        .filter(|c| !matches!(c, '\u{0300}'..='\u{036F}'))
        .map(|c| match c.to_lowercase().next().unwrap_or(c) {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// Parses weekdays. Short 3-letter forms (`ter`, `dom`, `seg`, `qua`, `qui`, `sex`, `sab`)
/// are only accepted when `allow_short` is true OR when followed by an abbreviation dot (`ter.`),
/// avoiding false positives in PT-BR phrases like `"Ter reunião"` or `"Dom de ensinar"`.
fn parse_weekday(word: &str, allow_short: bool) -> Option<u8> {
    let has_dot = word.ends_with('.');
    let norm = normalize_word(word);
    match norm.as_str() {
        "segunda" | "segunda-feira" | "monday" => Some(1),
        "terca" | "terca-feira" | "tuesday" => Some(2),
        "quarta" | "quarta-feira" | "wednesday" => Some(3),
        "quinta" | "quinta-feira" | "thursday" => Some(4),
        "sexta" | "sexta-feira" | "friday" => Some(5),
        "sabado" | "saturday" => Some(6),
        "domingo" | "sunday" => Some(7),
        "seg" | "mon" if allow_short || has_dot => Some(1),
        "ter" | "tue" | "tues" if allow_short || has_dot => Some(2),
        "qua" | "wed" if allow_short || has_dot => Some(3),
        "qui" | "thu" | "thur" | "thurs" if allow_short || has_dot => Some(4),
        "sex" | "fri" if allow_short || has_dot => Some(5),
        "sab" | "sat" if allow_short || has_dot => Some(6),
        "dom" | "sun" if allow_short || has_dot => Some(7),
        _ => None,
    }
}

fn safe_add_days(base: NaiveDate, days: i64) -> Option<NaiveDate> {
    if !(0..=MAX_RELATIVE_DAYS).contains(&days) {
        return None;
    }
    base.checked_add_signed(Duration::days(days))
}

fn next_weekday(today: NaiveDate, target_iso: u8, force_next_week: bool) -> NaiveDate {
    let current = today.weekday().number_from_monday() as i64;
    let target = target_iso as i64;
    let mut delta = (target - current).rem_euclid(7);
    if delta == 0 {
        delta = 7;
    } else if force_next_week && delta < 7 {
        delta += 7;
    }
    today + Duration::days(delta)
}

/// Heuristic to avoid reading Portuguese feminine ordinals (`segunda versão`, `terça parte`)
/// as weekdays when there is no preceding date context and no punctuation separating the words.
fn is_ordinal_weekday_use(words: &[Word<'_>], used: &[bool], idx: usize, norm_word: &str) -> bool {
    if !matches!(
        norm_word,
        "segunda" | "terca" | "quarta" | "quinta" | "sexta"
    ) {
        return false;
    }
    if trim_trailing_punct(words[idx].text) != words[idx].text {
        return false;
    }
    let next_idx = idx + 1;
    if next_idx >= words.len() || used[next_idx] {
        return false;
    }
    let next = normalize_word(words[next_idx].text);
    // "sexta via Zoom": here `via` is a preposition, so the weekday stands.
    if next == "via"
        && trim_trailing_punct(words[next_idx].text) == words[next_idx].text
        && next_idx + 1 < words.len()
        && !used[next_idx + 1]
        && !matches!(
            normalize_word(words[next_idx + 1].text).as_str(),
            "de" | "da" | "do" | "das" | "dos"
        )
    {
        return false;
    }
    matches!(
        next.as_str(),
        "versao"
            | "versoes"
            | "edicao"
            | "edicoes"
            | "parte"
            | "partes"
            | "etapa"
            | "etapas"
            | "fase"
            | "fases"
            | "parcela"
            | "parcelas"
            | "rodada"
            | "rodadas"
            | "revisao"
            | "revisoes"
            | "tentativa"
            | "tentativas"
            | "via"
            | "vias"
            | "opcao"
            | "opcoes"
            | "secao"
            | "secoes"
            | "temporada"
            | "temporadas"
            | "geracao"
            | "geracoes"
            | "camada"
            | "camadas"
    )
}

fn parse_date_at(
    words: &[Word<'_>],
    used: &[bool],
    idx: usize,
    today: NaiveDate,
    has_date_context: bool,
) -> Option<(NaiveDate, usize)> {
    if idx >= words.len() || used[idx] {
        return None;
    }

    let w0 = normalize_word(words[idx].text);

    // "depois de amanhã"
    if w0 == "depois"
        && idx + 2 < words.len()
        && !used[idx + 1]
        && !used[idx + 2]
        && normalize_word(words[idx + 1].text) == "de"
        && normalize_word(words[idx + 2].text) == "amanha"
    {
        return Some((today + Duration::days(2), 3));
    }

    // "em N dias" / "in N days" (safe bounds, zero overflow!)
    if matches!(w0.as_str(), "em" | "in")
        && idx + 2 < words.len()
        && !used[idx + 1]
        && !used[idx + 2]
        && let Ok(n) = trim_trailing_punct(words[idx + 1].text).parse::<i64>()
        && n >= 0
    {
        let unit = normalize_word(words[idx + 2].text);
        if matches!(unit.as_str(), "dia" | "dias" | "day" | "days") {
            return safe_add_days(today, n).map(|d| (d, 3));
        }
        if matches!(unit.as_str(), "semana" | "semanas" | "week" | "weeks") {
            let days = n.checked_mul(7)?;
            return safe_add_days(today, days).map(|d| (d, 3));
        }
    }

    // "próxima terça" / "proximo sabado" / "next friday"
    if matches!(w0.as_str(), "proxima" | "proximo" | "next")
        && idx + 1 < words.len()
        && !used[idx + 1]
    {
        if let Some(wd) = parse_weekday(words[idx + 1].text, true) {
            return Some((next_weekday(today, wd, true), 2));
        }
        let unit = normalize_word(words[idx + 1].text);
        if matches!(unit.as_str(), "semana" | "week") {
            return Some((today + Duration::days(7), 2));
        }
    }

    match w0.as_str() {
        "hoje" | "today" => return Some((today, 1)),
        "amanha" | "tomorrow" => return Some((today + Duration::days(1), 1)),
        _ => {}
    }

    if (has_date_context || !is_ordinal_weekday_use(words, used, idx, &w0))
        && let Some(wd) = parse_weekday(words[idx].text, has_date_context)
    {
        return Some((next_weekday(today, wd, false), 1));
    }

    let cleaned = trim_trailing_punct(words[idx].text);

    // ISO YYYY-MM-DD
    if let Ok(d) = NaiveDate::parse_from_str(cleaned, "%Y-%m-%d") {
        return Some((d, 1));
    }

    // DD/MM/YYYY or DD/MM (skip common fractions like `1/2`, `3/4` unless preceded by date context)
    if let Some(d) = parse_slash_date(cleaned, today, has_date_context) {
        return Some((d, 1));
    }

    None
}

fn parse_slash_date(raw: &str, today: NaiveDate, has_date_context: bool) -> Option<NaiveDate> {
    let parts: Vec<&str> = raw.split('/').collect();
    if parts.len() == 2 {
        if !has_date_context && matches!(raw, "1/2" | "1/3" | "1/4" | "2/3" | "3/4") {
            return None;
        }
        let day: u32 = parts[0].parse().ok()?;
        let month: u32 = parts[1].parse().ok()?;
        let mut date = NaiveDate::from_ymd_opt(today.year(), month, day)?;
        if date < today {
            date = NaiveDate::from_ymd_opt(today.year() + 1, month, day)?;
        }
        return Some(date);
    }
    if parts.len() == 3 {
        let day: u32 = parts[0].parse().ok()?;
        let month: u32 = parts[1].parse().ok()?;
        let mut year: i32 = parts[2].parse().ok()?;
        if year < 100 {
            year += 2000;
        }
        return NaiveDate::from_ymd_opt(year, month, day);
    }
    None
}

fn parse_recurrence_at(
    words: &[Word<'_>],
    used: &[bool],
    idx: usize,
    today: NaiveDate,
) -> Option<(RecurrenceRule, String, usize)> {
    let w0 = normalize_word(words[idx].text);

    match w0.as_str() {
        "diariamente" | "daily" => return Some((RecurrenceRule::Daily, "Todo dia".into(), 1)),
        "semanalmente" | "weekly" => {
            return Some((
                RecurrenceRule::IntervalDays { days: 7 },
                "Toda semana".into(),
                1,
            ));
        }
        "mensalmente" | "monthly" => {
            let day = today.day() as u8;
            return Some((
                RecurrenceRule::MonthlyDay { day },
                format!("Todo dia {day}"),
                1,
            ));
        }
        _ => {}
    }

    // "a cada N dias/semanas" (checked arithmetic!)
    if w0 == "a"
        && idx + 3 < words.len()
        && !used[idx + 1]
        && !used[idx + 2]
        && !used[idx + 3]
        && normalize_word(words[idx + 1].text) == "cada"
        && let Ok(n) = trim_trailing_punct(words[idx + 2].text).parse::<u16>()
        && n > 0
    {
        let unit = normalize_word(words[idx + 3].text);
        if matches!(unit.as_str(), "dia" | "dias") && (n as i64) <= MAX_RELATIVE_DAYS {
            return Some((
                RecurrenceRule::IntervalDays { days: n },
                format!("A cada {n} dias"),
                4,
            ));
        }
        if matches!(unit.as_str(), "semana" | "semanas") && n <= MAX_INTERVAL_WEEKS {
            let days = n.checked_mul(7)?;
            return Some((
                RecurrenceRule::IntervalDays { days },
                format!("A cada {n} sem."),
                4,
            ));
        }
    }

    // "todos os dias"
    if w0 == "todos"
        && idx + 2 < words.len()
        && !used[idx + 1]
        && !used[idx + 2]
        && normalize_word(words[idx + 1].text) == "os"
        && normalize_word(words[idx + 2].text) == "dias"
    {
        return Some((RecurrenceRule::Daily, "Todo dia".into(), 3));
    }

    // "todo ...", "toda ...", "todas ...", "every ..."
    if matches!(w0.as_str(), "todo" | "toda" | "todas" | "every")
        && idx + 1 < words.len()
        && !used[idx + 1]
    {
        let w1 = normalize_word(words[idx + 1].text);

        if matches!(w1.as_str(), "dia" | "day") {
            if idx + 2 < words.len()
                && !used[idx + 2]
                && let Ok(day) = trim_trailing_punct(words[idx + 2].text).parse::<u8>()
                && (1..=31).contains(&day)
            {
                return Some((
                    RecurrenceRule::MonthlyDay { day },
                    format!("Todo dia {day}"),
                    3,
                ));
            }
            return Some((RecurrenceRule::Daily, "Todo dia".into(), 2));
        }

        // "every N days/weeks" (checked arithmetic!)
        if w0 == "every"
            && idx + 2 < words.len()
            && !used[idx + 2]
            && let Ok(n) = trim_trailing_punct(words[idx + 1].text).parse::<u16>()
            && n > 0
        {
            let unit = normalize_word(words[idx + 2].text);
            if matches!(unit.as_str(), "day" | "days") && (n as i64) <= MAX_RELATIVE_DAYS {
                return Some((
                    RecurrenceRule::IntervalDays { days: n },
                    format!("A cada {n} dias"),
                    3,
                ));
            }
            if matches!(unit.as_str(), "week" | "weeks") && n <= MAX_INTERVAL_WEEKS {
                let days = n.checked_mul(7)?;
                return Some((
                    RecurrenceRule::IntervalDays { days },
                    format!("A cada {n} sem."),
                    3,
                ));
            }
        }

        if matches!(w1.as_str(), "semana" | "week") {
            return Some((
                RecurrenceRule::IntervalDays { days: 7 },
                "Toda semana".into(),
                2,
            ));
        }

        if matches!(w1.as_str(), "mes" | "month") {
            let day = today.day() as u8;
            return Some((
                RecurrenceRule::MonthlyDay { day },
                format!("Todo dia {day}"),
                2,
            ));
        }

        // "toda seg", "toda seg e qua", "every mon and wed"
        if let Some(first_wd) = parse_weekday(words[idx + 1].text, true) {
            let mut weekdays = vec![first_wd];
            let mut cursor = idx + 2;
            while cursor < words.len() && !used[cursor] {
                let tok = normalize_word(words[cursor].text);
                if matches!(tok.as_str(), "e" | "and") {
                    if cursor + 1 < words.len()
                        && !used[cursor + 1]
                        && let Some(next_wd) = parse_weekday(words[cursor + 1].text, true)
                    {
                        weekdays.push(next_wd);
                        cursor += 2;
                        continue;
                    }
                    break;
                }
                if let Some(next_wd) = parse_weekday(words[cursor].text, true) {
                    weekdays.push(next_wd);
                    cursor += 1;
                    continue;
                }
                break;
            }
            weekdays.sort_unstable();
            weekdays.dedup();
            let names: Vec<&str> = weekdays.iter().map(|d| weekday_short_pt(*d)).collect();
            return Some((
                RecurrenceRule::Weekly { weekdays },
                format!("Toda {}", names.join(", ")),
                cursor - idx,
            ));
        }
    }

    None
}

fn parse_time_block_at(
    words: &[Word<'_>],
    used: &[bool],
    idx: usize,
    has_time_prep: bool,
) -> Option<(TimeBlock, usize, bool)> {
    let raw = trim_trailing_punct(words[idx].text);

    // Range like `14h-16h`, `14:30-16:00`, `2pm-4pm`
    if let Some((left, right)) = raw.split_once('-')
        && let (Some(start), Some(end)) =
            (parse_clock_minutes(left, true), parse_clock_minutes(right, true))
        && end > start
    {
        return Some((
            TimeBlock {
                start_minute: start,
                duration_minutes: end - start,
            },
            1,
            false,
        ));
    }

    // Spoken range (`das 14h às 16h`, `de 6h às 8h`, `14h até 16h`, `2pm to 4pm`).
    // Allow low bare start hours (`1h..6h`) only with an explicit range preposition (`de`/`from`/`das`)
    // or range-only connector (`até`/`to`/`until`) so `Estudar 2h às 14h` stays a duration + 14:00.
    if idx + 2 < words.len() && !used[idx + 1] && !used[idx + 2] {
        let conn = normalize_word(words[idx + 1].text);
        if matches!(conn.as_str(), "as" | "a" | "ate" | "to" | "until") {
            let allow_low_start = has_time_prep
                || preposition_start(words, used, idx, &["de", "from"]) < idx
                || matches!(conn.as_str(), "ate" | "to" | "until");
            if let Some(start) = parse_clock_minutes(raw, allow_low_start)
                && let Some(end) = parse_clock_minutes(words[idx + 2].text, true)
                && end > start
            {
                return Some((
                    TimeBlock {
                        start_minute: start,
                        duration_minutes: end - start,
                    },
                    3,
                    true,
                ));
            }
        }
    }

    // Single time (`14h`, `14h30`, `14:30`, `2pm`, `às 2h`) + optional trailing duration
    let start = parse_clock_minutes(raw, has_time_prep)?;

    let mut consumed = 1;
    let mut duration = 30u16;

    if idx + 1 < words.len() && !used[idx + 1] {
        let next_norm = normalize_word(words[idx + 1].text);
        if matches!(next_norm.as_str(), "por" | "for")
            && idx + 2 < words.len()
            && !used[idx + 2]
            && let Some(dur) = parse_duration_minutes(trim_trailing_punct(words[idx + 2].text))
        {
            duration = dur;
            consumed = 3;
        } else if let Some(dur) = parse_duration_minutes(trim_trailing_punct(words[idx + 1].text)) {
            duration = dur;
            consumed = 2;
        }
    }

    Some((
        TimeBlock {
            start_minute: start,
            duration_minutes: duration,
        },
        consumed,
        false,
    ))
}

fn parse_clock_minutes(raw: &str, allow_low_bare_hour: bool) -> Option<u16> {
    let s = trim_trailing_punct(raw).trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }

    if let Some(base) = s.strip_suffix("am").or_else(|| s.strip_suffix("pm")) {
        let is_pm = s.ends_with("pm");
        let (h, m) = if let Some((hs, ms)) = base.split_once(':') {
            (hs.parse::<u16>().ok()?, ms.parse::<u16>().ok()?)
        } else {
            (base.parse::<u16>().ok()?, 0)
        };
        if !(1..=12).contains(&h) || m >= 60 {
            return None;
        }
        let h24 = match (h, is_pm) {
            (12, false) => 0,
            (12, true) => 12,
            (x, true) => x + 12,
            (x, false) => x,
        };
        return Some(h24 * 60 + m);
    }

    if let Some((hs, ms)) = s.split_once(':') {
        let h: u16 = hs.parse().ok()?;
        let m: u16 = ms.parse().ok()?;
        if h < 24 && m < 60 && ms.len() == 2 {
            return Some(h * 60 + m);
        }
        return None;
    }

    if let Some((hs, ms)) = s.split_once('h') {
        if hs.is_empty() || !hs.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let h: u16 = hs.parse().ok()?;
        let m: u16 = if ms.is_empty() {
            // Standalone `1h`..`6h` without `às`/`at` or range is usually a duration ("Estudar 2h"), not 02:00 AM.
            if !allow_low_bare_hour && (1..=6).contains(&h) {
                return None;
            }
            0
        } else if ms.len() == 2 && ms.chars().all(|c| c.is_ascii_digit()) {
            ms.parse().ok()?
        } else {
            return None;
        };
        if h < 24 && m < 60 {
            return Some(h * 60 + m);
        }
    }

    None
}

fn parse_duration_minutes(raw: &str) -> Option<u16> {
    let s = trim_trailing_punct(raw).trim().to_ascii_lowercase();
    if let Some(v) = s.strip_suffix("hrs").or_else(|| s.strip_suffix("hr")) {
        let h: u16 = v.parse().ok()?;
        return (h > 0 && h <= 12).then_some(h * 60);
    }
    if let Some((hs, ms)) = s.split_once('h') {
        let h: u16 = hs.parse().ok()?;
        if h == 0 || h > 12 {
            return None;
        }
        let m: u16 = if ms.is_empty() {
            0
        } else {
            let ms = ms
                .strip_suffix("min")
                .or_else(|| ms.strip_suffix('m'))
                .unwrap_or(ms);
            ms.parse().ok()?
        };
        return (m < 60).then_some(h * 60 + m);
    }
    if let Some(v) = s.strip_suffix("min").or_else(|| s.strip_suffix('m')) {
        let m: u16 = v.parse().ok()?;
        return (m > 0 && m <= 1440).then_some(m);
    }
    None
}

fn first_date_for_recurrence(rule: &RecurrenceRule, today: NaiveDate) -> NaiveDate {
    match rule {
        RecurrenceRule::Daily
        | RecurrenceRule::IntervalDays { .. }
        | RecurrenceRule::AfterCompletionDays { .. } => today,
        RecurrenceRule::Weekly { weekdays } => {
            let today_iso = today.weekday().number_from_monday() as u8;
            if weekdays.contains(&today_iso) {
                return today;
            }
            for offset in 1..=7 {
                let c = today + Duration::days(offset);
                if weekdays.contains(&(c.weekday().number_from_monday() as u8)) {
                    return c;
                }
            }
            today
        }
        RecurrenceRule::MonthlyDay { day } => {
            let target = (*day).clamp(1, 31) as u32;
            let this_month = clamped_month_date(today.year(), today.month(), target);
            if this_month >= today {
                this_month
            } else {
                let (y, m) = if today.month() == 12 {
                    (today.year() + 1, 1)
                } else {
                    (today.year(), today.month() + 1)
                };
                clamped_month_date(y, m, target)
            }
        }
    }
}

fn weekday_short_pt(iso: u8) -> &'static str {
    match iso {
        1 => "seg",
        2 => "ter",
        3 => "qua",
        4 => "qui",
        5 => "sex",
        6 => "sáb",
        _ => "dom",
    }
}

fn format_short_date(date: NaiveDate, today: NaiveDate) -> String {
    let delta = (date - today).num_days();
    match delta {
        0 => "Hoje".into(),
        1 => "Amanhã".into(),
        -1 => "Ontem".into(),
        _ if date.year() != today.year() => date.format("%d/%m/%Y").to_string(),
        _ => date.format("%d/%m").to_string(),
    }
}

fn format_time_block(tb: TimeBlock) -> String {
    let sh = tb.start_minute / 60;
    let sm = tb.start_minute % 60;
    let end = (tb.start_minute + tb.duration_minutes) % (24 * 60);
    let eh = end / 60;
    let em = end % 60;
    format!("{sh:02}:{sm:02}–{eh:02}:{em:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rich_portuguese_sentence() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let parsed = parse(
            "Revisar seção 3 amanhã 14h-16h prazo sexta p1 #Mestrado/Dissertação @escrita",
            today,
        );

        assert_eq!(parsed.clean_title, "Revisar seção 3");
        assert_eq!(
            parsed.planned_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap())
        );
        assert_eq!(
            parsed.time_block,
            Some(TimeBlock {
                start_minute: 14 * 60,
                duration_minutes: 120
            })
        );
        assert_eq!(
            parsed.deadline,
            Some(NaiveDate::from_ymd_opt(2026, 12, 4).unwrap())
        );
        assert_eq!(parsed.priority, Some(Priority::P1));
        assert_eq!(
            parsed.project_path,
            Some(vec!["Mestrado".to_string(), "Dissertação".to_string()])
        );
        assert_eq!(parsed.tags, vec!["escrita".to_string()]);
    }

    #[test]
    fn no_panics_on_extreme_numbers() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let p1 = parse("Tarefa em 99999999 dias", today);
        assert_eq!(p1.planned_date, None);
        let p2 = parse("Tarefa a cada 10000 semanas", today);
        assert_eq!(p2.recurrence, None);
        let p3 = parse("Task every 65000 weeks", today);
        assert_eq!(p3.recurrence, None);
    }

    #[test]
    fn avoids_ptbr_false_positives_and_strips_trailing_punctuation() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();

        let p1 = parse("Ter reunião com orientador", today);
        assert_eq!(p1.planned_date, None);
        assert_eq!(p1.clean_title, "Ter reunião com orientador");

        let p2 = parse("Dom de ensinar", today);
        assert_eq!(p2.planned_date, None);

        let p3 = parse("Revisar issue #42", today);
        assert_eq!(p3.project_path, None);
        assert_eq!(p3.clean_title, "Revisar issue #42");

        let p4 = parse("Ler 1/2 do capítulo", today);
        assert_eq!(p4.planned_date, None);

        let p5 = parse("Estudar 2h hoje", today);
        assert_eq!(p5.time_block, None);
        assert_eq!(p5.planned_date, Some(today));

        let p6 = parse("Comprar pão 14h, #Mercado, @casa,", today);
        assert_eq!(p6.project_path, Some(vec!["Mercado".to_string()]));
        assert_eq!(p6.tags, vec!["casa".to_string()]);
        assert_eq!(
            p6.time_block,
            Some(TimeBlock {
                start_minute: 14 * 60,
                duration_minutes: 30
            })
        );
    }

    #[test]
    fn monthly_day_31_uses_actual_31st_not_28th() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let parsed = parse("Fechar mês todo dia 31", today);
        assert_eq!(
            parsed.planned_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 31).unwrap())
        );
    }

    #[test]
    fn parses_english_and_duration() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let parsed = parse(
            "Review paper tomorrow 2:30pm for 90m due 15/12 p2 @reading",
            today,
        );

        assert_eq!(parsed.clean_title, "Review paper");
        assert_eq!(
            parsed.planned_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap())
        );
        assert_eq!(
            parsed.time_block,
            Some(TimeBlock {
                start_minute: 14 * 60 + 30,
                duration_minutes: 90
            })
        );
        assert_eq!(
            parsed.deadline,
            Some(NaiveDate::from_ymd_opt(2026, 12, 15).unwrap())
        );
        assert_eq!(parsed.priority, Some(Priority::P2));
        assert_eq!(parsed.tags, vec!["reading".to_string()]);
    }

    #[test]
    fn respects_ignored_raw_tokens_for_literal_escape() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let input = "Comprar livro sobre amanhã p2";
        let escaped = parse_with_ignored_raws(input, today, &["amanhã".to_string()]);
        assert_eq!(escaped.clean_title, "Comprar livro sobre amanhã");
        assert_eq!(escaped.planned_date, None);
        assert_eq!(escaped.priority, Some(Priority::P2));
    }

    #[test]
    fn ignored_raws_folds_unicode_case_for_portuguese_accents() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let input = "Comprar livro sobre AMANHÃ p2";
        let escaped = parse_with_ignored_raws(input, today, &["amanhã".to_string()]);
        assert_eq!(escaped.clean_title, "Comprar livro sobre AMANHÃ");
        assert_eq!(escaped.planned_date, None);
        assert_eq!(escaped.priority, Some(Priority::P2));
    }

    #[test]
    fn parses_compound_hour_minute_durations() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        for input in [
            "Reunião 14h por 1h30m",
            "Reunião 14h por 1h30min",
            "Reunião 14h por 1h30",
        ] {
            let parsed = parse(input, today);
            assert_eq!(parsed.clean_title, "Reunião", "{input}");
            assert_eq!(
                parsed.time_block,
                Some(TimeBlock {
                    start_minute: 14 * 60,
                    duration_minutes: 90
                }),
                "{input}"
            );
        }
        assert_eq!(parse_duration_minutes("1h30m"), Some(90));
        assert_eq!(parse_duration_minutes("1h30min"), Some(90));
        assert_eq!(parse_duration_minutes("1h90m"), None);
    }

    #[test]
    fn parses_spoken_ranges_with_low_start_hours_without_breaking_durations() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let cases = [
            ("Aula de 6h às 8h", "Aula", 6 * 60, 120),
            ("Aula de 2h às 4h", "Aula", 2 * 60, 120),
            ("Aula de 2h a 4h", "Aula", 2 * 60, 120),
            ("Aula de 2h até 4h", "Aula", 2 * 60, 120),
            ("Plantão 2h até 6h", "Plantão", 2 * 60, 240),
            ("Class from 2h to 4h", "Class", 2 * 60, 120),
        ];
        for (input, title, start, dur) in cases {
            let parsed = parse(input, today);
            assert_eq!(parsed.clean_title, title, "{input}");
            assert_eq!(
                parsed.time_block,
                Some(TimeBlock {
                    start_minute: start,
                    duration_minutes: dur
                }),
                "{input}"
            );
        }

        // Bare duration before `às <hour>` must stay literal and parse only the clock time.
        let dur_then_time = parse("Estudar 2h às 14h", today);
        assert_eq!(dur_then_time.clean_title, "Estudar 2h");
        assert_eq!(
            dur_then_time.time_block,
            Some(TimeBlock {
                start_minute: 14 * 60,
                duration_minutes: 30
            })
        );
    }

    #[test]
    fn recurrence_weekday_not_overwritten_by_time_block() {
        let tuesday = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let parsed = parse("Ler toda sexta 14h", tuesday);
        assert_eq!(parsed.clean_title, "Ler");
        assert_eq!(
            parsed.planned_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 4).unwrap())
        );
        assert_eq!(
            parsed.time_block,
            Some(TimeBlock {
                start_minute: 14 * 60,
                duration_minutes: 30
            })
        );
    }

    #[test]
    fn ignored_compound_deadline_keeps_all_words_literal() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let input = "📚 ação prazo amanhã";
        let escaped = parse_with_ignored_raws(input, today, &["prazo amanhã".to_string()]);
        assert_eq!(escaped.clean_title, "📚 ação prazo amanhã");
        assert_eq!(escaped.deadline, None);
        assert_eq!(escaped.planned_date, None);
        assert!(escaped.spans.is_empty());
    }

    #[test]
    fn recognizes_decomposed_nfd_accents() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        // `amanha` + combining tilde U+0303
        let input = "Estudar amanha\u{0303}";
        let parsed = parse(input, today);
        assert_eq!(parsed.clean_title, "Estudar");
        assert_eq!(
            parsed.planned_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 2).unwrap())
        );
        assert_eq!(parsed.spans.len(), 1);
        assert_eq!(&input[parsed.spans[0].start..parsed.spans[0].end], "amanha\u{0303}");
    }

    #[test]
    fn strips_prepositions_attached_to_dates_and_times() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let cases = [
            ("Reunião amanhã às 14h", "Reunião"),
            ("Entregar relatório para sexta", "Entregar relatório"),
            ("Viagem no dia 25/12", "Viagem"),
            ("Almoço no domingo às 12h30", "Almoço"),
            ("Call on friday at 2pm", "Call"),
            ("Aula das 14h às 16h", "Aula"),
            ("Aula de 14h a 16h hoje", "Aula"),
        ];
        for (input, title) in cases {
            assert_eq!(parse(input, today).clean_title, title, "{input}");
        }
        // Prepositions not attached to a recognized date or time stay in the title.
        assert_eq!(
            parse("Ligar para Ana amanhã", today).clean_title,
            "Ligar para Ana"
        );
        assert_eq!(
            parse("Aula de 2h hoje", today).clean_title,
            "Aula de 2h"
        );
    }

    #[test]
    fn parses_spoken_time_range() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        for input in ["Aula das 14h às 16h", "Aula 14h até 16h", "Class 2pm to 4pm"] {
            assert_eq!(
                parse(input, today).time_block,
                Some(TimeBlock {
                    start_minute: 14 * 60,
                    duration_minutes: 120
                }),
                "{input}"
            );
        }
    }

    #[test]
    fn deadline_accepts_connectors_before_date() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        for input in [
            "Enviar artigo até o dia 15/12",
            "Enviar artigo até dia 15/12",
            "Enviar artigo prazo dia 15/12",
            "Enviar artigo due on 15/12",
        ] {
            let parsed = parse(input, today);
            assert_eq!(parsed.clean_title, "Enviar artigo", "{input}");
            assert_eq!(parsed.planned_date, None, "{input}");
            assert_eq!(
                parsed.deadline,
                NaiveDate::from_ymd_opt(2026, 12, 15),
                "{input}"
            );
        }
    }

    #[test]
    fn escaping_span_with_preposition_keeps_full_text() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let input = "Reunião às 14h";
        let raw = parse(input, today).spans[0].raw.clone();
        assert_eq!(raw, "às 14h");
        let escaped = parse_with_ignored_raws(input, today, &[raw]);
        assert_eq!(escaped.clean_title, input);
        assert!(escaped.spans.is_empty());
    }

    #[test]
    fn labels_show_year_when_it_differs_from_today() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        assert_eq!(
            parse("Viagem 15/01", today).spans[0].label,
            "15/01/2027"
        );
        assert_eq!(parse("Viagem 15/12", today).spans[0].label, "15/12");
    }

    #[test]
    fn ignores_portuguese_ordinals_before_ordinal_nouns() {
        // Wednesday 2026-12-23 -> next Friday is 2026-12-25, next Monday is 2026-12-28.
        let today = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();

        for input in [
            "Revisar segunda versão",
            "Revisar segunda versão.",
            "Ler quarta edição",
            "Fazer a terça parte",
            "Enviar sexta parcela",
            "Segunda via do RG",
            "Pedir segunda via",
        ] {
            let parsed = parse(input, today);
            assert_eq!(parsed.planned_date, None, "{input}");
            assert_eq!(parsed.clean_title, input, "{input}");
            assert!(parsed.spans.is_empty(), "{input}");
        }

        let via_with_priority = parse("Pedir segunda via p1", today);
        assert_eq!(via_with_priority.planned_date, None);
        assert_eq!(via_with_priority.priority, Some(Priority::P1));
        assert_eq!(via_with_priority.clean_title, "Pedir segunda via");

        for (input, expected_title) in [
            ("Entregar segunda versão sexta", "Entregar segunda versão"),
            (
                "Pagar segunda via do boleto sexta",
                "Pagar segunda via do boleto",
            ),
        ] {
            let parsed = parse(input, today);
            assert_eq!(
                parsed.planned_date,
                Some(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap()),
                "{input}"
            );
            assert_eq!(parsed.clean_title, expected_title, "{input}");
        }
    }

    #[test]
    fn preserves_weekdays_with_context_punctuation_feira_or_ambiguous_nouns() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        let monday = Some(NaiveDate::from_ymd_opt(2026, 12, 28).unwrap());

        for (input, expected_title) in [
            ("Reunião segunda", "Reunião"),
            ("Reunião na segunda com orientador", "Reunião com orientador"),
            ("Segunda reunião com Ana", "reunião com Ana"),
            ("segunda-feira", ""),
            ("Revisar segunda, versão final", "Revisar versão final"),
        ] {
            let parsed = parse(input, today);
            assert_eq!(parsed.planned_date, monday, "{input}");
            assert_eq!(parsed.clean_title, expected_title, "{input}");
        }

        let deadline = parse("prazo segunda", today);
        assert_eq!(deadline.deadline, monday);
        assert_eq!(deadline.planned_date, None);
        assert_eq!(deadline.clean_title, "");

        for (input, expected_day) in [
            ("Segunda aula", 28),
            ("Segunda prova", 28),
            ("Segunda consulta", 28),
            ("Segunda entrega", 28),
        ] {
            let parsed = parse(input, today);
            assert_eq!(
                parsed.planned_date,
                Some(NaiveDate::from_ymd_opt(2026, 12, expected_day).unwrap()),
                "{input}"
            );
        }

        let zoom = parse("Reunião sexta via Zoom", today);
        assert_eq!(
            zoom.planned_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap())
        );
        assert_eq!(zoom.clean_title, "Reunião via Zoom");

        let meet = parse("Reunião segunda via Meet", today);
        assert_eq!(meet.planned_date, monday);
        assert_eq!(meet.clean_title, "Reunião via Meet");

        let teams = parse("Call quarta via Teams às 14h", today);
        assert_eq!(
            teams.planned_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 30).unwrap())
        );
        assert_eq!(
            teams.time_block,
            Some(TimeBlock {
                start_minute: 14 * 60,
                duration_minutes: 30
            })
        );
        assert_eq!(teams.clean_title, "Call via Teams");

        let zoom_class = parse("Aula quinta via Zoom 14h", today);
        assert_eq!(
            zoom_class.planned_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 24).unwrap())
        );
        assert_eq!(
            zoom_class.time_block,
            Some(TimeBlock {
                start_minute: 14 * 60,
                duration_minutes: 30
            })
        );
        assert_eq!(zoom_class.clean_title, "Aula via Zoom");
    }
}
