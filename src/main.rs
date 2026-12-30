mod calls;
mod check;
mod convert;
mod data;
mod hcl;
mod limits;
mod plan;
mod provider;
mod report;
mod shapes;
mod shared;
use anyhow::{Context, Result, bail};
use std::{
    collections::BTreeSet,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

pub const NAME: &str = env!("CARGO_PKG_NAME");
/// The command that people type
const BIN: &str = env!("CARGO_BIN_NAME");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
struct Options {
    dir: PathBuf,
    plan: Option<PathBuf>,
    exclude: BTreeSet<String>,
    warn: bool,
    skipped: bool,
    format: String,
    /// Arguments passed to terraform plan as they are
    plan_args: Vec<String>,
    required_version: Option<String>,
}

fn version() -> String {
    format!("{NAME} {VERSION} (rules {})", data::data().rules_version)
}
fn help() -> String {
    format!(
        "{}

Runs terraform plan and stops on settings that AWS would reject during apply.

Usage: {BIN} [options] [-- terraform plan arguments]

  --plan <file>        check a saved plan (or terraform show -json output) instead of running plan
  --exclude <id,...>   rule ids to skip
  --warn               report findings as warnings and exit 0
  --skipped            list the rules that could not be checked
  --format <f>         text (default), json, github
  -C <dir>             directory of the configuration
  --version

Config file: .{NAME}.hcl
  required_version = \"{VERSION}\"   # refuse to run with any other version
  exclude          = [\"pf-...\"]
  enforce          = false         # same as --warn

Set TF_BIN to run something other than terraform.

Exit code: 0 no errors, 1 errors found, 2 could not check",
        version()
    )
}

/// The config file. exclude and enforce have the same names as in cdk-preflight
fn read_config(o: &mut Options) -> Result<()> {
    use hcl_edit::expr::Expression as E;
    let path = o.dir.join(format!(".{NAME}.hcl"));
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    let body: hcl_edit::structure::Body =
        text.parse().with_context(|| path.display().to_string())?;
    for a in body.attributes() {
        match (a.key.as_str(), &a.value) {
            ("exclude", E::Array(ids)) => {
                for id in ids.iter() {
                    let id = id.as_str().context("exclude must be a list of rule ids")?;
                    o.exclude.insert(id.into());
                }
            }
            ("enforce", E::Bool(v)) => o.warn |= !*v.value(),
            ("required_version", E::String(v)) => o.required_version = Some(v.as_str().into()),
            (k, _) => bail!("{}: unknown or malformed setting \"{k}\"", path.display()),
        }
    }
    Ok(())
}

fn terraform() -> Command {
    Command::new(std::env::var("TF_BIN").unwrap_or_else(|_| "terraform".into()))
}

/// Turns a saved plan into JSON. What is JSON already is read as it is
fn show(mut terraform: Command, dir: &Path, file: &Path) -> Result<Vec<u8>> {
    let raw = std::fs::read(file).with_context(|| file.display().to_string())?;
    if raw.first() == Some(&b'{') {
        return Ok(raw);
    }
    let r = terraform
        .args(["show", "-json"])
        .arg(std::path::absolute(file)?)
        .current_dir(dir)
        .output()
        .context("could not run terraform")?;
    if !r.status.success() {
        bail!(
            "terraform show failed\n{}",
            String::from_utf8_lossy(&r.stderr)
        );
    }
    // hashicorp/setup-terraform on GitHub wraps terraform and can add lines before the output
    let start = r
        .stdout
        .split_inclusive(|c| *c == b'\n')
        .take_while(|line| line.first() != Some(&b'{'))
        .map(<[u8]>::len)
        .sum::<usize>();
    Ok(r.stdout[start..].to_vec())
}

pub fn terraform_json(terraform: Command, dir: &Path, file: &Path) -> Result<serde_json::Value> {
    serde_json::from_slice(&show(terraform, dir, file)?).context("the plan is not readable")
}

/// Runs the plan and returns where it was saved. When the user passes -out, that file is used.
/// Otherwise it goes in .terraform, so the apply command that plan prints at the end works as it is.
fn run_plan(o: &Options) -> Result<PathBuf> {
    let given = o.plan_args.iter().enumerate().find_map(|(i, a)| {
        let a = a
            .strip_prefix('-')
            .map(|x| x.strip_prefix('-').unwrap_or(x))?;
        match a.strip_prefix("out")? {
            "" => o.plan_args.get(i + 1).cloned(),
            x => x.strip_prefix('=').map(String::from),
        }
    });
    let mut c = terraform();
    c.args(["plan", "-input=false"]).current_dir(&o.dir);
    let file = match given {
        Some(f) => PathBuf::from(f),
        None => {
            let data = std::env::var("TF_DATA_DIR").unwrap_or_else(|_| ".terraform".into());
            let f = Path::new(&data).join(format!("{NAME}.tfplan"));
            c.arg(format!("-out={}", f.display()));
            f
        }
    };
    // When stdout is for a machine, drop what plan prints
    if o.format == "json" {
        c.stdout(Stdio::null());
    }
    let s = c
        .args(&o.plan_args)
        .status()
        .context("could not run terraform")?;
    if !s.success() {
        bail!("terraform plan failed, nothing was checked");
    }
    Ok(o.dir.join(file))
}

fn parse_args() -> Result<Option<Options>> {
    let mut o = Options {
        dir: ".".into(),
        format: "text".into(),
        ..Default::default()
    };
    let mut args = std::env::args().skip(1);
    while let Some(x) = args.next() {
        let mut value = || args.next().with_context(|| format!("{x} needs a value"));
        match x.as_str() {
            "-h" | "--help" => {
                println!("{}", help());
                return Ok(None);
            }
            "--version" => {
                println!("{}", version());
                return Ok(None);
            }
            "--plan" => o.plan = Some(value()?.into()),
            "--exclude" => o
                .exclude
                .extend(value()?.split(',').map(|s| s.trim().to_string())),
            "--warn" => o.warn = true,
            "--skipped" => o.skipped = true,
            "--format" => {
                o.format = value()?;
                if !["text", "json", "github"].contains(&o.format.as_str()) {
                    bail!("unknown format {}", o.format);
                }
            }
            "-C" => o.dir = value()?.into(),
            "--" => {
                o.plan_args = args.collect();
                break;
            }
            _ => bail!("unknown option {x} (see {BIN} --help)"),
        }
    }
    Ok(Some(o))
}

fn run() -> Result<bool> {
    let Some(mut o) = parse_args()? else {
        return Ok(true);
    };
    read_config(&mut o)?;
    if let Some(r) = &o.required_version
        && r != VERSION
    {
        bail!("this configuration needs {NAME} {r}, but this is {VERSION}");
    }
    let known: BTreeSet<_> = data::data()
        .rules
        .iter()
        .filter_map(|r| r["id"].as_str())
        .chain(limits::RULES)
        .chain(calls::RULES)
        .collect();
    let unknown: Vec<_> = o
        .exclude
        .iter()
        .filter(|id| !known.contains(id.as_str()))
        .cloned()
        .collect();
    if !unknown.is_empty() {
        bail!("unknown rule id(s) in exclude: {}", unknown.join(", "));
    }
    let file = match &o.plan {
        Some(p) => p.clone(),
        None => run_plan(&o)?,
    };
    let plan = terraform_json(terraform(), &o.dir, &file)?;
    let report = check::check(&plan, &o.dir, &o.exclude, o.warn)?;
    // Ignore write errors, so that a pipe that closes early does not end in a crash
    let _ = std::io::stdout().write_all(report.render(&o.format, o.skipped).as_bytes());
    if o.format == "github"
        && let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY")
    {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .context("GITHUB_STEP_SUMMARY")?;
        f.write_all(report.markdown().as_bytes())?;
    }
    Ok(report.errors() == 0)
}

fn main() -> ExitCode {
    if provider::requested() {
        return match provider::serve() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{NAME}: {e:#}");
                ExitCode::FAILURE
            }
        };
    }
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("{NAME}: {e:#}");
            ExitCode::from(2)
        }
    }
}
