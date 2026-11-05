//! Fixtures for the virtualised list page: rows of mixed height, no network.

/// One row of the fixture list: a title line and a body of 1 to 6 lines.
#[derive(Debug, Clone)]
pub struct Row {
    /// Title line.
    pub title: String,
    /// Body, one or more lines.
    pub body: String,
}

/// Rows of the named fixture: `short` (20 rows), `long` (10 000 mixed-height rows),
/// `empty`, and the timeline fixtures `timeline_short` (4 rows, fits the viewport) and
/// `timeline_long` (10 000 rows). Unknown names give `short`.
pub fn rows(fixture: &str) -> Vec<Row> {
    match fixture {
        "empty" => Vec::new(),
        "long" | "timeline_long" => (0..10_000).map(row).collect(),
        "timeline_short" => (0..4).map(row).collect(),
        _ => (0..20).map(row).collect(),
    }
}

/// Row `index`; the body height cycles through 1 to 6 lines.
fn row(index: usize) -> Row {
    let lines = 1 + index % 6;
    let body = (0..lines)
        .map(|line| format!("Line {line} of row {index}"))
        .collect::<Vec<_>>()
        .join("\n");
    Row {
        title: format!("Row {index}"),
        body,
    }
}
