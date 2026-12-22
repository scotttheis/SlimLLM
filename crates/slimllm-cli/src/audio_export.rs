//! CLI handler for `slimllm audio export`.

use std::io::Write as _;
use std::path::Path;

use anyhow::{Context as _, bail};
use clap::ValueEnum;
use slimllm_audio::book::{load_book, valid_book_name};
use slimllm_audio::export::{ExportOutcome, ExportProgress, export_book};
use slimllm_audio::{Cancel, ExportFormat};

use crate::Ctx;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum ExportFormatArg {
    Mp3,
    M4b,
}

impl From<ExportFormatArg> for ExportFormat {
    fn from(format: ExportFormatArg) -> Self {
        match format {
            ExportFormatArg::Mp3 => Self::Mp3,
            ExportFormatArg::M4b => Self::M4b,
        }
    }
}

pub fn export(
    ctx: &Ctx,
    book_name: &str,
    output: &Path,
    requested_format: Option<ExportFormatArg>,
) -> anyhow::Result<()> {
    if !valid_book_name(book_name) {
        bail!("invalid saved book name '{book_name}'");
    }
    let books_dir = ctx.config.audio.resolve_books_dir(ctx.paths.data_dir());
    let book_dir = books_dir.join(book_name);
    let book =
        load_book(&book_dir).with_context(|| format!("cannot load saved book '{book_name}'"))?;
    let format = match requested_format {
        Some(format) => format.into(),
        None => match format_from_extension(output) {
            Some(format) => format,
            None => ctx.config.audio.export_format,
        },
    };
    let cancel = Cancel::new();
    let mut stdout = std::io::stdout();
    let outcome = export_book(
        &book,
        &book_dir,
        output,
        format,
        &ctx.config.audio.ffmpeg,
        &cancel,
        |progress: ExportProgress| {
            print!(
                "\rExporting line {} of {}",
                progress.lines_done, progress.lines_total
            );
            let _ = stdout.flush();
        },
    )?;
    match outcome {
        ExportOutcome::Cancelled => println!("\nExport cancelled."),
        ExportOutcome::Completed(report) => {
            println!();
            println!(
                "Exported {} ({:.1} seconds, {} lines skipped).",
                report.output.display(),
                report.duration_seconds,
                report.lines_skipped
            );
        }
    }
    Ok(())
}

fn format_from_extension(output: &Path) -> Option<ExportFormat> {
    match output.extension()?.to_str()? {
        extension if extension.eq_ignore_ascii_case("mp3") => Some(ExportFormat::Mp3),
        extension if extension.eq_ignore_ascii_case("m4b") => Some(ExportFormat::M4b),
        _ => None,
    }
}
