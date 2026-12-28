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

fn cap_line(line: &str) -> (String, bool) {
    const LIMIT: usize = 240;
    if line.len() <= LIMIT {
        return (line.to_owned(), false);
    }
    let mut end = LIMIT;
    while end > 0 && !line.is_char_boundary(end) {
        end -= 1;
    }
    (format!("{}…", &line[..end]), true)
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
            text.push_str(&format!("… lines {next}-{} omitted\n", start - 1));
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
        text.push_str(&format!("… lines {next}-{target_end} omitted\n"));
    }
    let complete =
        windows.len() == 1 && windows[0].0 == target_start && windows[0].1 == target_end && !capped;
    (text, complete, capped, first, last)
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
    start_line: i64,
    end_line: i64,
    terms: &[String],
    allowance: usize,
    full: bool,
) -> Option<SourceEvidence> {
    if allowance < 160 || start_line < 1 || end_line < start_line {
        return None;
    }
    let root_path = Path::new(root).canonicalize().ok()?;
    let file = root_path.join(path).canonicalize().ok()?;
    if !file.starts_with(&root_path) {
        return None;
    }
    let source = fs::read_to_string(file).ok()?;
    let source_lines: Vec<&str> = source.lines().collect();
    let target_start = start_line as usize;
    let target_end = (end_line as usize).min(source_lines.len());
    if target_start > target_end {
        return None;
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
    while evidence.0.len() > allowance && windows[0].1 > windows[0].0 {
        windows[0].1 -= 1;
        evidence = render_windows(&source_lines, target_start, target_end, &windows);
    }
    if evidence.0.len() > allowance || evidence.3 == usize::MAX {
        return None;
    }
    let (text, complete, capped, first, last) = evidence;
    Some(SourceEvidence {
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
    let evidence_count = count.min(5);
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
