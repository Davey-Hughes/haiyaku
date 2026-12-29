//! The editable, versioned draft format shared by library callers and the CLI.

use std::fmt::Write as _;

use ::toml::{Table, Value};

use super::{ChapterDraft, Decision, Draft, Editor, Excluded, Issue, IssueKind, Severity, Story, Target};
use crate::{Error, Result};

impl Draft {
    /// Save the draft as editable TOML, including unresolved entries and prior issue explanations.
    pub fn to_toml(&self) -> Result<String> {
        let header = Table::from_iter([
            ("format".into(), i64::from(self.format).into()),
            ("block_version".into(), i64::from(self.block_version).into()),
            ("sha256".into(), self.sha256.as_str().into()),
        ]);
        let mut text = ::toml::to_string(&header).map_err(|error| invalid(format!("serialize draft: {error}")))?;
        for story in &self.stories {
            let mut row = entry_fields(&story.id, &story.title, &story.start, story.decision);
            row.insert("end".into(), write_target(&story.end));
            write_story(&mut text, row, &story.chapters).map_err(|error| invalid(error.to_string()))?;
        }
        for gap in &self.excluded {
            let mut row = entry_fields(&gap.id, &gap.title, &gap.start, gap.decision);
            row.insert("end".into(), write_target(&gap.end));
            write_row(&mut text, "excluded", row).map_err(|error| invalid(error.to_string()))?;
        }
        for issue in &self.issues {
            let mut row = Table::from_iter([
                ("kind".into(), issue.kind.toml_name().into()),
                ("severity".into(), issue.severity.toml_name().into()),
                ("message".into(), issue.message.as_str().into()),
            ]);
            if let Some(entry) = &issue.entry {
                row.insert("entry".into(), entry.as_str().into());
            }
            if let Some(target) = &issue.target {
                row.insert("target".into(), write_target(target));
            }
            write_row(&mut text, "issue", row).map_err(|error| invalid(error.to_string()))?;
        }
        Ok(text)
    }
}

impl Editor {
    /// Resume an editable draft for this EPUB without rerunning detection.
    ///
    /// Rejects incompatible drafts and invalid entry ids. Incomplete reviews and unresolved
    /// boundaries are allowed; [`Editor::check`] returns their current diagnostics.
    pub fn resume(&self, text: &str) -> Result<Draft> {
        let mut table: Table = text.parse().map_err(|error| invalid(format!("parse draft: {error}")))?;
        let draft = Draft {
            format: number(required(&mut table, "format")?, "format")?,
            block_version: number(required(&mut table, "block_version")?, "block_version")?,
            sha256: string(required(&mut table, "sha256")?, "sha256")?,
            stories: rows(&mut table, "story", read_story)?,
            excluded: rows(&mut table, "excluded", read_exclusion)?,
            issues: rows(&mut table, "issue", read_issue)?,
        };
        reject_unknown(table)?;
        // Keep the saved explanations in the draft. Only freshly checked issues can reject it.
        if let Some(issue) = self.check(&draft).issues.into_iter().find(|issue| {
            matches!(issue.kind, IssueKind::SourceMismatch | IssueKind::VersionMismatch | IssueKind::InvalidId)
        }) {
            return Err(invalid(issue.message));
        }
        Ok(draft)
    }
}

fn entry_fields(id: &str, title: &str, start: &Target, decision: Decision) -> Table {
    Table::from_iter([
        ("id".into(), id.into()),
        ("title".into(), title.into()),
        ("start".into(), write_target(start)),
        ("decision".into(), decision.toml_name().into()),
    ])
}

fn write_row(text: &mut String, name: &str, fields: Table) -> std::fmt::Result {
    // Document serialization expands tables into headings; value formatting keeps targets inline.
    writeln!(text, "\n[[{name}]]")?;
    for (key, value) in fields {
        writeln!(text, "{key} = {value}")?;
    }
    Ok(())
}

fn write_story(text: &mut String, fields: Table, chapters: &[ChapterDraft]) -> std::fmt::Result {
    write_row(text, "story", fields)?;
    if chapters.is_empty() {
        return writeln!(text, "chapters = []");
    }
    writeln!(text, "chapters = [")?;
    for chapter in chapters {
        let fields = entry_fields(&chapter.id, &chapter.title, &chapter.start, chapter.decision);
        writeln!(text, "  {},", Value::Table(fields))?;
    }
    writeln!(text, "]")
}

fn write_target(target: &Target) -> Value {
    let fields = match target {
        Target::Anchor(href) => return href.as_str().into(),
        Target::Block { path, block } => {
            Table::from_iter([("path".into(), path.as_str().into()), ("block".into(), i64::from(*block).into())])
        }
        Target::BookEnd => Table::from_iter([("end".into(), true.into())]),
        Target::Missing => Table::from_iter([("missing".into(), true.into())]),
    };
    fields.into()
}

fn read_story(mut row: Table) -> Result<Story> {
    let story = Story {
        id: string(required(&mut row, "id")?, "id")?,
        title: string(required(&mut row, "title")?, "title")?,
        start: read_target(required(&mut row, "start")?, "start")?,
        end: read_target(required(&mut row, "end")?, "end")?,
        decision: Decision::from_toml(&string(required(&mut row, "decision")?, "decision")?)?,
        chapters: read_rows(required(&mut row, "chapters")?, "chapters", read_chapter)?,
    };
    reject_unknown(row)?;
    Ok(story)
}

fn read_chapter(mut row: Table) -> Result<ChapterDraft> {
    let chapter = ChapterDraft {
        id: string(required(&mut row, "id")?, "id")?,
        title: string(required(&mut row, "title")?, "title")?,
        start: read_target(required(&mut row, "start")?, "start")?,
        decision: Decision::from_toml(&string(required(&mut row, "decision")?, "decision")?)?,
    };
    reject_unknown(row)?;
    Ok(chapter)
}

fn read_exclusion(mut row: Table) -> Result<Excluded> {
    let gap = Excluded {
        id: string(required(&mut row, "id")?, "id")?,
        title: string(required(&mut row, "title")?, "title")?,
        start: read_target(required(&mut row, "start")?, "start")?,
        end: read_target(required(&mut row, "end")?, "end")?,
        decision: Decision::from_toml(&string(required(&mut row, "decision")?, "decision")?)?,
    };
    reject_unknown(row)?;
    Ok(gap)
}

fn read_issue(mut row: Table) -> Result<Issue> {
    let issue = Issue {
        kind: IssueKind::from_toml(&string(required(&mut row, "kind")?, "kind")?)?,
        severity: Severity::from_toml(&string(required(&mut row, "severity")?, "severity")?)?,
        entry: row.remove("entry").map(|value| string(value, "entry")).transpose()?,
        target: row.remove("target").map(|value| read_target(value, "target")).transpose()?,
        message: string(required(&mut row, "message")?, "message")?,
    };
    reject_unknown(row)?;
    Ok(issue)
}

fn read_target(value: Value, key: &str) -> Result<Target> {
    match value {
        Value::String(href) => Ok(Target::Anchor(href)),
        Value::Table(mut fields)
            if fields.len() == 2 && fields.contains_key("path") && fields.contains_key("block") =>
        {
            let path = string(required(&mut fields, "path")?, "path")?;
            let block = number(required(&mut fields, "block")?, "block")?;
            Ok(Target::Block { path, block })
        }
        Value::Table(fields) if fields.len() == 1 && fields.get("end") == Some(&Value::Boolean(true)) => {
            Ok(Target::BookEnd)
        }
        Value::Table(fields) if fields.len() == 1 && fields.get("missing") == Some(&Value::Boolean(true)) => {
            Ok(Target::Missing)
        }
        _ => Err(invalid(format!(
            "{key}: expected an anchor, {{ path, block }}, {{ end = true }} or {{ missing = true }}"
        ))),
    }
}

fn required(table: &mut Table, key: &str) -> Result<Value> {
    table.remove(key).ok_or_else(|| invalid(format!("missing field {key:?}")))
}

fn reject_unknown(table: Table) -> Result<()> {
    match table.keys().next() {
        Some(key) => Err(invalid(format!("unknown field {key:?}"))),
        None => Ok(()),
    }
}

fn string(value: Value, key: &str) -> Result<String> {
    match value {
        Value::String(text) => Ok(text),
        _ => Err(invalid(format!("{key}: expected a string"))),
    }
}

fn number(value: Value, key: &str) -> Result<u32> {
    value
        .as_integer()
        .and_then(|number| u32::try_from(number).ok())
        .ok_or_else(|| invalid(format!("{key}: expected an unsigned 32-bit integer")))
}

fn rows<T>(table: &mut Table, key: &str, read_row: fn(Table) -> Result<T>) -> Result<Vec<T>> {
    table.remove(key).map_or(Ok(Vec::new()), |value| read_rows(value, key, read_row))
}

fn read_rows<T>(value: Value, key: &str, read_row: fn(Table) -> Result<T>) -> Result<Vec<T>> {
    let Value::Array(values) = value else { return Err(invalid(format!("{key}: expected an array of tables"))) };
    values
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            let context = format!("{key}[{}]", index + 1);
            match value {
                Value::Table(table) => read_row(table).map_err(|error| match error {
                    Error::Invalid(message) => invalid(format!("{context}: {message}")),
                    other => other,
                }),
                _ => Err(invalid(format!("{context}: expected a table"))),
            }
        })
        .collect()
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

// Each on-disk spelling has a single definition for both directions.
macro_rules! toml_names {
    ($ty:ident { $($variant:ident => $name:literal),+ $(,)? }) => {
        impl $ty {
            fn toml_name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }

            fn from_toml(name: &str) -> Result<Self> {
                match name {
                    $($name => Ok(Self::$variant),)+
                    _ => Err(invalid(format!("unknown {} {name:?}", stringify!($ty)))),
                }
            }
        }
    };
}

toml_names!(Decision { Pending => "pending", Kept => "kept", Excluded => "excluded" });
toml_names!(Severity { Warning => "warning", Error => "error" });
toml_names!(IssueKind {
    NeedsDivision => "needs-division",
    AmbiguousGrouping => "ambiguous-grouping",
    MixedVolume => "mixed-volume",
    BrokenTarget => "broken-target",
    MissingTarget => "missing-target",
    BoundaryOrder => "boundary-order",
    UnassignedMaterial => "unassigned-material",
    SourceMismatch => "source-mismatch",
    VersionMismatch => "version-mismatch",
    InvalidId => "invalid-id",
    PendingReview => "pending-review",
    EmptyRange => "empty-range",
    Overlap => "overlap",
    ChapterGap => "chapter-gap",
});
