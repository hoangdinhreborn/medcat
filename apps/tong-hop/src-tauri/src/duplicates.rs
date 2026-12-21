use std::collections::{BTreeMap, BTreeSet};

use crate::domain::{self, Tool};
use crate::models::{Mark, RunRow};

pub(crate) struct RowContext<'a> {
    pub file: Option<(usize, &'a str)>,
    pub index: usize,
    pub row: &'a RunRow,
}

#[derive(Clone)]
pub(crate) struct DuplicateGroup {
    pub rows: Vec<usize>,
    pub target: String,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Domain(domain::QueueWriteKey),
    Candidate(String),
}

struct Item {
    context: usize,
    target: String,
}

fn selected_candidate(row: &RunRow, first_fallback: bool) -> Option<&str> {
    row.choice.as_deref().or_else(|| {
        if first_fallback {
            row.record.candidates.first().map(|c| c.id.as_str())
        } else {
            match row.record.candidates.as_slice() {
                [only] => Some(only.id.as_str()),
                _ => None,
            }
        }
    })
}

pub(crate) fn find_duplicates(
    tool: Tool,
    rows: &[RowContext<'_>],
    first_fallback: bool,
    fallback_candidate: bool,
) -> Vec<DuplicateGroup> {
    if tool == Tool::Lookup {
        return Vec::new();
    }
    let mut items = Vec::new();
    let mut keys_by_row: BTreeMap<Key, Vec<usize>> = BTreeMap::new();
    for (position, context) in rows.iter().enumerate() {
        if context.row.state != Mark::Ready {
            continue;
        }
        let Some(selection) = selected_candidate(context.row, first_fallback) else {
            continue;
        };
        let target = context
            .row
            .record
            .candidates
            .iter()
            .find(|candidate| candidate.id == selection)
            .map(|candidate| candidate.label.clone())
            .unwrap_or_else(|| selection.to_string());
        let keys = match domain::queue_write_keys(tool, &context.row.record, selection) {
            Some(keys) => {
                let keys: Vec<Key> = keys.into_iter().flatten().map(Key::Domain).collect();
                if keys.is_empty() && fallback_candidate {
                    vec![Key::Candidate(selection.to_string())]
                } else {
                    keys
                }
            }
            None if fallback_candidate => vec![Key::Candidate(selection.to_string())],
            None => continue,
        };
        let item = items.len();
        items.push(Item {
            context: position,
            target,
        });
        for key in keys {
            keys_by_row.entry(key).or_default().push(item);
        }
    }
    let mut groups = Vec::new();
    let mut seen = BTreeSet::new();
    for occurrences in keys_by_row.values() {
        if occurrences.len() < 2 {
            continue;
        }
        let mut row_positions: Vec<usize> = occurrences
            .iter()
            .map(|&item| items[item].context)
            .collect();
        row_positions.sort_unstable();
        row_positions.dedup();
        if row_positions.len() < 2 {
            continue;
        }
        let target = items[occurrences[0]].target.clone();
        if seen.insert((row_positions.clone(), target.clone())) {
            groups.push(DuplicateGroup {
                rows: row_positions,
                target,
            });
        }
    }
    groups.sort_by(|a, b| {
        a.rows
            .cmp(&b.rows)
            .then_with(|| a.target.cmp(&b.target))
    });
    groups
}

fn clip(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let text: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", text.trim_end())
    } else {
        text
    }
}

fn line_number(row: &RunRow, index: usize) -> String {
    let head = row.record.detail.trim().split(" · ").next().unwrap_or("");
    if let Some(line) = head.strip_prefix("Dòng ")
        && !line.is_empty()
        && line.chars().all(|ch| ch.is_ascii_digit())
    {
        return format!("Dòng {line}");
    }
    format!("Dòng {}", index + 1)
}

fn row_reference(context: &RowContext<'_>) -> String {
    let line = line_number(context.row, context.index);
    let label = clip(context.row.record.label.trim(), 80);
    if label.is_empty() || label == line {
        line
    } else {
        format!("{line} ({label})")
    }
}

fn reference(context: &RowContext<'_>, include_file: bool) -> String {
    if include_file && let Some((file, name)) = context.file {
        let name = clip(name.trim(), 60);
        if name.is_empty() {
            format!("Tệp {} · {}", file + 1, row_reference(context))
        } else {
            format!("Tệp {} ({name}) · {}", file + 1, row_reference(context))
        }
    } else {
        row_reference(context)
    }
}

fn join_refs(refs: &[String]) -> String {
    match refs {
        [] => String::new(),
        [only] => only.clone(),
        [first, second] => format!("{first} và {second}"),
        _ => {
            let (last, rest) = refs.split_last().expect("non-empty refs");
            format!("{} và {last}", rest.join(", "))
        }
    }
}

fn occurrence_list(
    rows: &[RowContext<'_>],
    positions: &[usize],
    include_file: bool,
    max: usize,
) -> String {
    if positions.len() > max {
        let shown = max.saturating_sub(1).max(1);
        let refs: Vec<String> = positions
            .iter()
            .take(shown)
            .map(|&position| reference(&rows[position], include_file))
            .collect();
        format!(
            "{}; … và {} dòng khác",
            join_refs(&refs),
            positions.len() - shown
        )
    } else {
        let refs: Vec<String> = positions
            .iter()
            .map(|&position| reference(&rows[position], include_file))
            .collect();
        join_refs(&refs)
    }
}

pub(crate) fn duplicate_message(
    rows: &[RowContext<'_>],
    groups: &[DuplicateGroup],
    queue: bool,
) -> String {
    let mut parts = Vec::new();
    for group in groups.iter().take(5) {
        let refs = occurrence_list(rows, &group.rows, queue, 5);
        let target = clip(group.target.trim(), 100);
        let target = if target.is_empty() {
            "đã chọn".into()
        } else {
            format!("“{target}”")
        };
        parts.push(format!("{refs} cùng trỏ tới phiếu {target}"));
    }
    let more = groups.len().saturating_sub(5);
    if more > 0 {
        parts.push(format!("… và {more} nhóm dòng khác"));
    }
    let mut message = format!("Trùng phiếu: {}. Chọn phiếu khác hoặc bỏ qua một dòng.", parts.join("; "));
    if queue {
        message.push_str(" Không ghi hàng đợi.");
    }
    message
}

pub(crate) fn duplicate_markers(
    tool: Tool,
    rows: &[RowContext<'_>],
    first_fallback: bool,
    fallback_candidate: bool,
) -> Vec<Vec<String>> {
    let mut markers = vec![Vec::new(); rows.len()];
    for group in find_duplicates(tool, rows, first_fallback, fallback_candidate) {
        for &position in &group.rows {
            let include_file = rows[position].file.is_some();
            let others: Vec<usize> = group
                .rows
                .iter()
                .copied()
                .filter(|&other| other != position)
                .collect();
            let text = occurrence_list(rows, &others, include_file, 4);
            if !text.is_empty() && !markers[position].contains(&text) {
                markers[position].push(text);
            }
        }
    }
    markers
}
