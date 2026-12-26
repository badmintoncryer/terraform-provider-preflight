//! 保存した plan を実行ファイルに渡し、表示を丸ごと見比べる。
//! 表示を変えたときは UPDATE=1 cargo test で expected.txt を書き直し、差分を目で見る。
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

/// AWS で実際に apply して、15 個とも落ちることを確かめた設定（2026-12-26）
#[test]
fn reject() {
    snapshot("reject", 1);
}
/// reject と同じ 15 個を直したもの。15 個とも作れることを確かめた
#[test]
fn accept() {
    snapshot("accept", 0);
}
/// モジュール、for_each、リソースごとのリージョン
#[test]
fn module() {
    snapshot("module", 1);
}
/// まだ作っていないリソースへの参照。値が無くても、何を指しているかで分かるもの
#[test]
fn references() {
    snapshot("references", 1);
}
/// 変数の既定値が null のモジュール。書かれていない設定を、書かれているとは見ないこと
#[test]
fn nulls() {
    snapshot("nulls", 1);
}
#[test]
fn dynamic_block() {
    snapshot("dynamic", 1);
}

/// A replacement that would fail after the old one is gone, and one where the old one stays
#[test]
fn replace() {
    snapshot("replace", 1);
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
/// 注釈、ログの文、実行結果のページのまとめ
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

/// 設定ファイルだけを書き換えた写しで試す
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
