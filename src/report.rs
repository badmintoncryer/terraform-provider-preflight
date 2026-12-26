//! Findings, and how they are shown
use crate::data::data;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fmt::Write};

pub struct Finding {
    pub error: bool,
    /// Lowered to a warning because it is not certain, for example when a setting is not in the mapping
    pub unsure: bool,
    pub rule: String,
    pub address: String,
    pub file: String,
    pub line: usize,
    pub message: String,
    pub fix: String,
    pub url: String,
    /// The resource that Terraform destroys before it creates the replacement that would fail
    pub destroyed: Option<String>,
}
impl Finding {
    /// What this finding costs beyond a failed run
    pub fn loss(&self) -> Option<String> {
        self.destroyed.as_ref().map(|a| {
            format!(
                "{a} would be destroyed first, and its replacement would then fail to create. \
                 You would be left without it until this is fixed."
            )
        })
    }
    fn severity(&self) -> &'static str {
        if self.error { "error" } else { "warning" }
    }
}

pub struct Report {
    pub findings: Vec<Finding>,
    pub resources: usize,
    pub checked: usize,
    /// Rules that are relevant but cannot be checked on Terraform yet
    pub unchecked: Vec<String>,
    /// Resource types without any rule
    pub no_rules: BTreeSet<String>,
    /// Settings that are not known until apply and could not be looked into
    pub opaque: Vec<(String, Vec<String>)>,
    /// Findings skipped by a comment in the configuration
    pub ignored: usize,
}

/// Wraps between words
fn fold(s: &str, width: usize) -> String {
    let mut out = String::new();
    for line in s.lines() {
        let mut n = 0;
        for w in line.split(' ') {
            let len = w.chars().count();
            if n > 0 && n + 1 + len > width {
                out.push('\n');
                n = 0;
            } else if n > 0 {
                out.push(' ');
                n += 1;
            }
            out += w;
            n += len;
        }
        out.push('\n');
    }
    out.pop();
    out
}

impl Report {
    pub fn errors(&self) -> usize {
        self.findings.iter().filter(|f| f.error).count()
    }
    fn warnings(&self) -> usize {
        self.findings.len() - self.errors()
    }

    pub fn render(&self, format: &str, list_unchecked: bool) -> String {
        match format {
            "json" => format!("{:#}\n", self.json()),
            // Only 10 annotations of each kind are shown per step, so the log has everything as text
            "github" => self.github() + &self.text(list_unchecked),
            _ => self.text(list_unchecked),
        }
    }

    fn json(&self) -> Value {
        let findings: Vec<_> = self
            .findings
            .iter()
            .map(|f| {
                json!({
                    "severity": f.severity(), "unsure": f.unsure, "rule": f.rule, "address": f.address,
                    "file": f.file, "line": f.line, "message": f.message, "fix": f.fix, "url": f.url,
                    "destroyedFirst": f.destroyed,
                })
            })
            .collect();
        let opaque: Vec<_> = self
            .opaque
            .iter()
            .map(|(address, attributes)| json!({"address": address, "attributes": attributes}))
            .collect();
        json!({
            "rulesVersion": data().rules_version,
            "errors": self.errors(),
            "warnings": self.warnings(),
            "resources": self.resources,
            "rulesChecked": self.checked,
            "rulesNotChecked": self.unchecked,
            "typesWithoutRules": self.no_rules,
            "unknownUntilApply": opaque,
            "ignoredByComment": self.ignored,
            "findings": findings,
        })
    }

    /// GitHub Actions annotations, shown at the lines in the pull request
    fn github(&self) -> String {
        let esc = |s: &str| {
            s.replace('%', "%25")
                .replace('\r', "%0D")
                .replace('\n', "%0A")
        };
        let mut o = String::new();
        for f in &self.findings {
            // GitHub does not wrap long lines in annotations, it cuts them off
            let text = esc(&fold(
                &format!(
                    "{}{}: {}\nfix: {}",
                    f.loss().map(|l| l + "\n").unwrap_or_default(),
                    f.address,
                    f.message,
                    f.fix
                ),
                90,
            ));
            let _ = writeln!(
                o,
                "::{} file={},line={},title={}::{text}",
                f.severity(),
                f.file,
                f.line,
                f.rule
            );
        }
        o
    }

    /// The summary on the page of a GitHub Actions run
    pub fn markdown(&self) -> String {
        let cell = |s: &str| s.replace('|', "\\|").replace('\n', "<br>");
        let mut o = format!(
            "### {}\n\n{} errors, {} warnings in {} resources ({} rules checked)\n",
            crate::NAME,
            self.errors(),
            self.warnings(),
            self.resources,
            self.checked
        );
        if !self.findings.is_empty() {
            o += "\n| | Where | What | Fix |\n|---|---|---|---|\n";
        }
        for f in &self.findings {
            let mark = if f.error { "❌" } else { "⚠️" };
            let rule = if f.url.is_empty() {
                format!("`{}`", f.rule)
            } else {
                format!("[`{}`]({})", f.rule, f.url)
            };
            let _ = writeln!(
                o,
                "| {mark} | `{}`<br>{}:{} | {}{}<br>{rule} | {} |",
                cell(&f.address),
                f.file,
                f.line,
                f.loss()
                    .map(|l| format!("**{}**<br>", cell(&l)))
                    .unwrap_or_default(),
                cell(&f.message),
                cell(&f.fix)
            );
        }
        if !self.opaque.is_empty() {
            o += "\nNot checked, unknown until apply:\n\n";
            for (address, attributes) in &self.opaque {
                let _ = writeln!(o, "- `{address}` {}", attributes.join(", "));
            }
        }
        o
    }

    fn text(&self, list_unchecked: bool) -> String {
        let mut o = String::new();
        self.write_text(&mut o, list_unchecked)
            .expect("writing to a string");
        o
    }
    fn write_text(&self, o: &mut String, list_unchecked: bool) -> std::fmt::Result {
        for f in &self.findings {
            let mark = if f.error { "ERROR" } else { "WARN " };
            writeln!(o, "\n{mark} {}:{}  {}", f.file, f.line, f.address)?;
            if let Some(l) = f.loss() {
                writeln!(o, "  {l}")?;
            }
            writeln!(o, "  {}", f.message)?;
            if f.unsure {
                writeln!(
                    o,
                    "  (a setting on this resource is not covered yet, so this is only a warning)"
                )?;
            }
            if !f.fix.is_empty() {
                writeln!(o, "  fix: {}", f.fix)?;
            }
            writeln!(o, "  rule: {}", f.rule)?;
        }
        writeln!(
            o,
            "\n{} resources, {} rules checked: {} errors, {} warnings",
            self.resources,
            self.checked,
            self.errors(),
            self.warnings()
        )?;
        if self.ignored > 0 {
            writeln!(o, "{} findings ignored by comments", self.ignored)?;
        }
        for (address, attributes) in &self.opaque {
            writeln!(
                o,
                "not checked: {address} {} (unknown until apply)",
                attributes.join(", ")
            )?;
        }
        if !self.no_rules.is_empty() {
            let types: Vec<_> = self.no_rules.iter().map(String::as_str).collect();
            writeln!(o, "no rules yet: {}", types.join(", "))?;
        }
        if !self.unchecked.is_empty() {
            let n = self.unchecked.len();
            let tail = if list_unchecked {
                ":"
            } else {
                " (--skipped lists them)"
            };
            writeln!(
                o,
                "{n} rules for these resources cannot be checked on Terraform yet{tail}"
            )?;
            if list_unchecked {
                for id in &self.unchecked {
                    writeln!(o, "  {id}")?;
                }
            }
        }
        Ok(())
    }
}
