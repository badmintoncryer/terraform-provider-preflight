//! 指摘と、その表示
use crate::data::data;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fmt::Write};

pub struct Finding {
    pub error: bool,
    /// 対応表に無い設定がある、などで言い切れないために警告へ下げたもの
    pub unsure: bool,
    pub rule: String,
    pub address: String,
    pub file: String,
    pub line: usize,
    pub message: String,
    pub fix: String,
    pub url: String,
}
impl Finding {
    fn severity(&self) -> &'static str {
        if self.error { "error" } else { "warning" }
    }
}

pub struct Report {
    pub findings: Vec<Finding>,
    pub resources: usize,
    pub checked: usize,
    /// 関係はあるが、まだ Terraform では確かめられないルール
    pub unchecked: Vec<String>,
    /// ルールが 1 つも無いリソースの型
    pub no_rules: BTreeSet<String>,
    /// apply まで値が決まらず、中を見られなかった設定
    pub opaque: Vec<(String, Vec<String>)>,
}

/// 単語の間で折り返す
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
            // 注釈は 1 ステップに種類ごと 10 個までしか出ないので、ログには全部を文でも残す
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
            "findings": findings,
        })
    }

    /// GitHub Actions の注釈。PR の該当行に出る
    fn github(&self) -> String {
        let esc = |s: &str| {
            s.replace('%', "%25")
                .replace('\r', "%0D")
                .replace('\n', "%0A")
        };
        let mut o = String::new();
        for f in &self.findings {
            // GitHub は注釈の長い行を折り返さず、右が切れる
            let text = esc(&fold(
                &format!("{}: {}\nfix: {}", f.address, f.message, f.fix),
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

    /// GitHub Actions の実行結果のページに出すまとめ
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
                "| {mark} | `{}`<br>{}:{} | {}<br>{rule} | {} |",
                cell(&f.address),
                f.file,
                f.line,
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
