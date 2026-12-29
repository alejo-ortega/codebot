use crate::lexical::{lexical_tokens, token_match};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub(crate) struct SourceEvidence {
    pub(crate) text: String,
    pub(crate) bytes: usize,
    pub(crate) complete: bool,
    pub(crate) truncated: bool,
    pub(crate) start_line: usize,
    pub(crate) end_line: usize,
}

pub(crate) enum EvidenceLookup {
    Evidence(SourceEvidence),
    Stale,
    Missing,
}

fn terminal_safe(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for ch in line.chars() {
        match ch {
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push('\t'),
            '\u{b}' => out.push_str("\\v"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            '\u{1b}' => out.push_str("\\e"),
            ch if ch.is_control()
                || matches!(
                    ch,
                    '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
                ) =>
            {
                out.push_str(&format!("\\u{{{:x}}}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out
}

fn cap_line(line: &str) -> (String, bool) {
    const LIMIT: usize = 240;
    let safe = terminal_safe(line);
    let altered = safe.as_str() != line;
    if safe.len() <= LIMIT {
        return (safe, altered);
    }
    let mut end = LIMIT;
    while end > 0 && !safe.is_char_boundary(end) {
        end -= 1;
    }
    (format!("{}…", &safe[..end]), true)
}

fn omitted_lines_text(start: usize, end: usize) -> String {
    format!("… lines {start}-{end} omitted\n")
}

fn merge_windows(windows: &mut Vec<(usize, usize, f64)>) {
    windows.sort_by_key(|window| window.0);
    let mut merged: Vec<(usize, usize, f64)> = Vec::new();
    for window in windows.drain(..) {
        if let Some(last) = merged.last_mut()
            && window.0 <= last.1.saturating_add(1)
        {
            last.1 = last.1.max(window.1);
            last.2 = last.2.max(window.2);
            continue;
        }
        merged.push(window);
    }
    *windows = merged;
}

fn render_windows(
    source_lines: &[&str],
    target_start: usize,
    target_end: usize,
    windows: &[(usize, usize, f64)],
) -> (String, bool, bool, usize, usize) {
    let mut text = String::new();
    let mut next = target_start;
    let mut capped = false;
    let mut first = usize::MAX;
    let mut last = 0;
    for &(start, end, _) in windows {
        if start > next {
            text.push_str(&omitted_lines_text(next, start - 1));
        }
        for line_no in start..=end {
            let Some(line) = source_lines.get(line_no.saturating_sub(1)) else {
                continue;
            };
            let (line, was_capped) = cap_line(line);
            capped |= was_capped;
            text.push_str(&format!("{line_no}\t{line}\n"));
            first = first.min(line_no);
            last = last.max(line_no);
        }
        next = end.saturating_add(1);
    }
    if next <= target_end {
        text.push_str(&omitted_lines_text(next, target_end));
    }
    let complete =
        windows.len() == 1 && windows[0].0 == target_start && windows[0].1 == target_end && !capped;
    (text, complete, capped, first, last)
}

fn fit_contiguous_end(
    source_lines: &[&str],
    target_start: usize,
    target_end: usize,
    start: usize,
    end: usize,
    allowance: usize,
) -> usize {
    let mut cost = if start > target_start {
        omitted_lines_text(target_start, start - 1).len()
    } else {
        0
    };
    let mut best = start;
    for line_no in start..=end {
        let Some(line) = source_lines.get(line_no.saturating_sub(1)) else {
            continue;
        };
        let (line, _) = cap_line(line);
        cost += line_no.to_string().len() + 1 + line.len() + 1;
        let suffix = if line_no < target_end {
            omitted_lines_text(line_no + 1, target_end).len()
        } else {
            0
        };
        if cost + suffix > allowance {
            break;
        }
        best = line_no;
    }
    best
}

fn focused_windows(
    source_lines: &[&str],
    target_start: usize,
    target_end: usize,
    terms: &[String],
) -> Vec<(usize, usize, f64)> {
    let lead_end = target_end.min(target_start + 3);
    let mut windows = vec![(target_start, lead_end, 4.0)];
    for line_no in target_start..=target_end {
        let Some(line) = source_lines.get(line_no - 1) else {
            continue;
        };
        let line_tokens = lexical_tokens(line);
        let mut score: f64 = 0.0;
        for term in terms {
            for token in &line_tokens {
                score = score.max(token_match(term, token));
            }
        }
        if score > 0.0 {
            windows.push((
                line_no.saturating_sub(1).max(target_start),
                (line_no + 1).min(target_end),
                score,
            ));
        }
    }
    merge_windows(&mut windows);
    windows.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
    windows.truncate(5);
    windows.sort_by_key(|window| window.0);
    windows
}

pub(crate) fn definition_evidence(
    root: &str,
    path: &str,
    indexed_hash: &str,
    span: (i64, i64),
    terms: &[String],
    allowance: usize,
    full: bool,
) -> EvidenceLookup {
    let (start_line, end_line) = span;
    if allowance < 160 || start_line < 1 || end_line < start_line {
        return EvidenceLookup::Missing;
    }
    let root_path = match Path::new(root).canonicalize() {
        Ok(path) => path,
        Err(_) => return EvidenceLookup::Missing,
    };
    let file = match root_path.join(path).canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return EvidenceLookup::Stale;
        }
        Err(_) => return EvidenceLookup::Missing,
    };
    if !file.starts_with(&root_path) {
        return EvidenceLookup::Missing;
    }
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return EvidenceLookup::Stale;
        }
        Err(_) => return EvidenceLookup::Missing,
    };
    if indexed_hash.is_empty() || blake3::hash(&bytes).to_hex().as_str() != indexed_hash {
        return EvidenceLookup::Stale;
    }
    let source = match String::from_utf8(bytes) {
        Ok(source) => source,
        Err(_) => return EvidenceLookup::Missing,
    };
    let source_lines: Vec<&str> = source.lines().collect();
    let target_start = start_line as usize;
    let target_end = (end_line as usize).min(source_lines.len());
    if target_start > target_end {
        return EvidenceLookup::Missing;
    }

    let full_window = [(target_start, target_end, 8.0)];
    let (full_text, full_complete, full_capped, _, _) =
        render_windows(&source_lines, target_start, target_end, &full_window);
    let mut windows = if full || full_text.len() <= allowance {
        full_window.to_vec()
    } else {
        focused_windows(&source_lines, target_start, target_end, terms)
    };
    let mut evidence = render_windows(&source_lines, target_start, target_end, &windows);

    while evidence.0.len() > allowance && windows.len() > 1 {
        let remove = windows
            .iter()
            .enumerate()
            .skip(1)
            .min_by(|(_, a), (_, b)| a.2.total_cmp(&b.2).then(b.0.cmp(&a.0)))
            .map(|(index, _)| index);
        let Some(index) = remove else { break };
        windows.remove(index);
        evidence = render_windows(&source_lines, target_start, target_end, &windows);
    }
    if evidence.0.len() > allowance && windows[0].1 > windows[0].0 {
        windows[0].1 = fit_contiguous_end(
            &source_lines,
            target_start,
            target_end,
            windows[0].0,
            windows[0].1,
            allowance,
        );
        evidence = render_windows(&source_lines, target_start, target_end, &windows);
    }
    if evidence.0.len() > allowance || evidence.3 == usize::MAX {
        return EvidenceLookup::Missing;
    }
    let (text, complete, capped, first, last) = evidence;
    EvidenceLookup::Evidence(SourceEvidence {
        complete: complete && (!full || full_complete) && !full_capped,
        truncated: !complete || capped,
        bytes: text.len(),
        text,
        start_line: first,
        end_line: last,
    })
}

impl SourceEvidence {
    pub(crate) fn json(&self) -> Value {
        json!({
            "start_line": self.start_line,
            "end_line": self.end_line,
            "complete": self.complete,
            "truncated": self.truncated,
            "bytes": self.bytes,
            "text": self.text,
        })
    }
}

pub(crate) fn evidence_allowances(weights: &[f64], budget_bytes: usize) -> Vec<usize> {
    let count = weights.len();
    if count == 0 {
        return Vec::new();
    }
    let evidence_count = count.min(2);
    let reserve = 192 + evidence_count * 64;
    let pool = budget_bytes.saturating_sub(reserve);
    if pool < 160 {
        return vec![0; count];
    }
    let minimum = 320usize;
    let affordable = (pool / minimum).max(1).min(evidence_count);
    let floor_total = (minimum * affordable).min(pool);
    let shared_floor = floor_total / affordable;
    let remainder = pool.saturating_sub(shared_floor * affordable);
    let total_weight: f64 = weights.iter().take(affordable).copied().sum();
    let maximum_share = if affordable == 1 {
        pool
    } else {
        pool * 55 / 100
    };
    weights
        .iter()
        .enumerate()
        .map(|(index, weight)| {
            if index >= affordable {
                return 0;
            }
            let weighted = if total_weight > 0.0 {
                (remainder as f64 * *weight / total_weight) as usize
            } else {
                remainder / affordable
            };
            (shared_floor + weighted).min(maximum_share)
        })
        .collect()
}
