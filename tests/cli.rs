//! Gives a saved plan to the binary and compares everything it prints.
//! After changing the output, run UPDATE=1 cargo test to rewrite expected.txt, and read the diff.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn fixture(name: &str) -> PathBuf {
    Path::new("tests/fixtures").join(name)
}
fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tfpf"))
        .arg("-C")
        .arg(dir)
        .arg("--plan")
        .arg(fixture(dir.file_name().unwrap().to_str().unwrap()).join("plan.json"))
        .args(args)
        .output()
        .unwrap()
}
fn stdout(o: &Output) -> String {
    String::from_utf8(o.stdout.clone())
        .unwrap()
        .replace("\r\n", "\n")
}
fn stderr(o: &Output) -> String {
    String::from_utf8(o.stderr.clone()).unwrap()
}
fn snapshot(name: &str, code: i32) {
    let dir = fixture(name);
    let o = run(&dir, &[]);
    assert_eq!(o.status.code(), Some(code), "{}", stderr(&o));
    let file = dir.join("expected.txt");
    if std::env::var_os("UPDATE").is_some() {
        fs::write(&file, stdout(&o)).unwrap();
    }
    let want = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
    assert_eq!(stdout(&o), want);
}

/// All 15 really failed when they were applied on AWS (2026-12-26)
#[test]
fn reject() {
    snapshot("reject", 1);
}
/// The same 15 as in reject, fixed. All 15 could be created
#[test]
fn accept() {
    snapshot("accept", 0);
}
/// Limits of the AWS API that no rule is about
#[test]
fn limits() {
    snapshot("limits", 1);
}
/// AWS calls inside a state machine and a schedule, which the provider hands on as text
#[test]
fn calls() {
    snapshot("calls", 1);
}
/// Fields that need each other or shut each other out, which terraform plan takes. The right ones beside them pass, with the arguments
/// that the provider leaves out (2026-12-30)
#[test]
fn fields() {
    snapshot("fields", 1);
}
/// Modules, for_each, and a region per resource
#[test]
fn module() {
    snapshot("module", 1);
}
/// References to resources that do not exist yet. What they point at is enough, without a value
#[test]
fn references() {
    snapshot("references", 1);
}
/// A module whose variables default to null. Settings that are not written must not be taken as written
#[test]
fn nulls() {
    snapshot("nulls", 1);
}
#[test]
fn dynamic_block() {
    snapshot("dynamic", 1);
}

/// Several resources that a rule needs together, and arguments in another shape than the properties. No good may be in the findings
#[test]
fn shapes() {
    snapshot("shapes", 1);
    let o = run(&fixture("shapes"), &[]);
    assert!(!stdout(&o).contains("good"));
}

/// Other names of a resource, other resources that make the same thing, and resources that add to another. No good may be in the findings
#[test]
fn names() {
    snapshot("names", 1);
    let o = run(&fixture("names"), &[]);
    assert!(!stdout(&o).contains("good"));
}

/// Found by running the rules on thousands of public configurations
#[test]
fn public() {
    snapshot("public", 1);
}
/// Attributes that AWS may fill in, inside dynamic blocks too. The first two node groups are fine
#[test]
fn computed() {
    snapshot("computed", 1);
}
/// A replacement that would fail after the old one is gone, and one where the old one stays
#[test]
fn replace() {
    snapshot("replace", 1);
}
/// Changes to what exists: a problem that AWS already took is left alone, and one that the change brings is not
#[test]
fn existing() {
    snapshot("existing", 1);
}
/// A setting that is not written and one that is not known yet look the same in the plan
#[test]
fn certificate() {
    snapshot("certificate", 1);
}
/// `# tfpf:ignore <rule id>` comments
#[test]
fn ignore() {
    snapshot("ignore", 1);
}

#[test]
fn json_format() {
    let o = run(&fixture("reject"), &["--format", "json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["errors"], 15);
    assert_eq!(v["findings"].as_array().unwrap().len(), 15);
}
/// Annotations, the text in the log, and the summary on the page of the run
#[test]
fn github_format() {
    let summary = Path::new(env!("CARGO_TARGET_TMPDIR")).join("summary.md");
    let _ = fs::remove_file(&summary);
    let o = Command::new(env!("CARGO_BIN_EXE_tfpf"))
        .args(["-C", "tests/fixtures/dynamic", "--format", "github"])
        .args(["--plan", "tests/fixtures/dynamic/plan.json"])
        .env("GITHUB_STEP_SUMMARY", &summary)
        .output()
        .unwrap();
    let s = stdout(&o);
    let at = "::error file=tests/fixtures/dynamic/main.tf,line=";
    assert_eq!(s.lines().filter(|l| l.starts_with(at)).count(), 3, "{s}");
    assert!(s.contains("3 errors, 0 warnings"), "{s}");
    let md = fs::read_to_string(&summary).unwrap();
    assert_eq!(md.lines().filter(|l| l.starts_with("| ❌")).count(), 3);
}

#[test]
fn warn_exits_zero() {
    let o = run(&fixture("reject"), &["--warn"]);
    assert_eq!(o.status.code(), Some(0));
    assert!(stdout(&o).contains("0 errors, 15 warnings"));
}
#[test]
fn exclude() {
    let o = run(&fixture("reject"), &["--exclude", "tf-s3-object-tag-limit"]);
    assert!(stdout(&o).contains("14 errors"));
    let o = run(&fixture("reject"), &["--exclude", "pf-no-such-rule"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("pf-no-such-rule"));
}

/// Runs on a copy where only the config file differs
fn with_config(case: &str, config: &str) -> Output {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(case)
        .join("reject");
    fs::create_dir_all(&dir).unwrap();
    for f in ["main.tf", ".terraform.lock.hcl"] {
        fs::copy(fixture("reject").join(f), dir.join(f)).unwrap();
    }
    fs::write(dir.join(".tf-preflight.hcl"), config).unwrap();
    run(&dir, &[])
}
#[test]
fn config_file() {
    let o = with_config("exclude", "exclude = [\"tf-s3-object-tag-limit\"]\n");
    assert!(stdout(&o).contains("14 errors"));
    let o = with_config("enforce", "enforce = false\n");
    assert_eq!(o.status.code(), Some(0));
    let o = with_config("version", "required_version = \"0.0.1\"\n");
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("0.0.1"));
    let o = with_config("typo", "excludes = []\n");
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("excludes"));
}
