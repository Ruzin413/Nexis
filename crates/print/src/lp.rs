//! Printing with the programs of CUPS, `lp` and `lpstat`.

use std::path::Path;
use std::process::Command;

use crate::{Abilities, Error, Settings, Sheet, Sides};

fn asked(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn printers() -> Vec<String> {
    let names = asked("lpstat", &["-e"]).unwrap_or_default();
    names
        .lines()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn default_printer() -> Option<String> {
    let line = asked("lpstat", &["-d"])?;
    let name = line.rsplit_once(": ")?.1.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

pub fn abilities(printer: &str) -> Result<Abilities, Error> {
    let options = asked("lpoptions", &["-p", printer, "-l"])
        .ok_or_else(|| Error::NoPrinter(printer.to_owned()))?;
    let has = |key: &str| options.lines().any(|l| l.starts_with(key));
    Ok(Abilities {
        papers: Vec::new(),
        paper: 9,
        both_sides: has("Duplex") || has("sides"),
        color: has("ColorModel") || has("print-color-mode"),
        copies: 9999,
    })
}

/// Prints a PDF whose pages are all on paper like `sheet`.
pub fn print_pdf(settings: &Settings, sheet: &Sheet, pdf: &Path) -> Result<(), Error> {
    let sides = match settings.sides {
        Sides::One => "sides=one-sided",
        Sides::LongEdge => "sides=two-sided-long-edge",
        Sides::ShortEdge => "sides=two-sided-short-edge",
    };
    let media = format!("media=Custom.{}x{}", sheet.width, sheet.height);
    let mut command = Command::new("lp");
    command
        .args(["-d", &settings.printer, "-t", &settings.title])
        .args(["-n", &settings.copies.max(1).to_string()])
        .args(["-o", sides, "-o", &media]);
    if settings.collate {
        command.args(["-o", "collate=true"]);
    }
    if settings.gray {
        command.args(["-o", "print-color-mode=monochrome"]);
    }
    let out = command
        .arg("--")
        .arg(pdf)
        .output()
        .map_err(|e| Error::NoProgram(e.to_string()))?;
    match out.status.success() {
        true => Ok(()),
        false => Err(Error::Refused),
    }
}
