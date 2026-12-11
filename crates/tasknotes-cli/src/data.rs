//! `export`: the format a CLI export is written in, and the summary it
//! answers with. The Account sends the export; the rules (Exclude from AI
//! above all) are `tasknotes-core`'s.

use serde_json::{Value, json};
use tasknotes_core::export::{ExportFormat, ExportSummary};

use crate::contract::{self, CliError};

pub(crate) fn export_format(verb: &str) -> Result<ExportFormat, CliError> {
    match verb {
        "json" => Ok(ExportFormat::Json),
        "markdown" => Ok(ExportFormat::Markdown),
        _ => Err(CliError::invalid(
            "Usage: tasknotes export <json|markdown> --out PATH",
        )),
    }
}

pub(crate) fn export_summary(summary: &ExportSummary) -> Value {
    json!({
        "destination": summary.destination.display().to_string(),
        "format": contract::to_value(&summary.format),
        "lists": summary.lists,
        "tasks": summary.tasks,
        "note_folders": summary.note_folders,
        "notes": summary.notes,
        "note_links": summary.note_links,
        "private_notes": summary.private_notes,
    })
}
