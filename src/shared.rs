//! One process of the AWS provider for the inner plan and terraform show.
//!
//! Terraform starts the AWS provider for every command and asks it for all of its schemas, which is most of what the check
//! takes. The provider can also run by itself (-debug, made for its developers), and terraform then connects to it
//! (TF_REATTACH_PROVIDERS). Whatever is not as expected here means that terraform starts its own, as it always did.
use hcl_edit::{
    expr::{Expression, ObjectKey},
    structure::Body,
};
use serde_json::{Map, Value, json};
use std::{
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::Duration,
};

pub const VAR: &str = "TF_REATTACH_PROVIDERS";
/// Runs the provider until our end of its input closes. That also happens when this process is killed, so nothing is left behind
const RUN: &str = r#"trap '' INT; "$0" -debug & p=$!; exec >&-; read _; kill "$p""#;

pub struct Aws {
    child: Child,
    lines: Receiver<String>,
    /// The name that terraform has for the provider
    source: String,
    address: Option<String>,
}
impl Aws {
    /// Does not wait until the provider is up. env leaves out what terraform set for this process
    pub fn start(sockets: &Path, env: impl Fn(&Path) -> Command) -> Option<Aws> {
        if cfg!(not(unix)) || std::env::var_os(VAR).is_some() || overridden() {
            return None;
        }
        let (source, exe) = installed(&data_dir())?;
        let mut child = env(Path::new("sh"))
            .args(["-c", RUN])
            .arg(std::path::absolute(exe).ok()?)
            .env("PLUGIN_UNIX_SOCKET_DIR", sockets)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let out = child.stdout.take()?;
        let (tx, lines) = channel();
        // Reads on after the line that counts, so that the provider never waits for a full pipe
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tx.send(l);
            }
        });
        Some(Aws {
            child,
            lines,
            source,
            address: None,
        })
    }
    /// The value of TF_REATTACH_PROVIDERS. None when the provider does not come up
    pub fn address(&mut self) -> Option<&str> {
        while self.address.is_none() {
            let l = self.lines.recv_timeout(Duration::from_secs(10)).ok()?;
            self.address = address(&l, &self.source);
        }
        self.address.as_deref()
    }
}
impl Drop for Aws {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}
/// What the provider prints, with the name that terraform has for it
fn address(line: &str, source: &str) -> Option<String> {
    let v = line.trim().strip_prefix("TF_REATTACH_PROVIDERS='")?;
    let v: Map<String, Value> = serde_json::from_str(v.strip_suffix('\'')?).ok()?;
    let at = v.into_iter().next()?.1;
    Some(json!({ source: at }).to_string())
}

fn data_dir() -> PathBuf {
    std::env::var_os("TF_DATA_DIR")
        .unwrap_or(".terraform".into())
        .into()
}
/// Whether the CLI configuration may name another build of a provider than the installed one
fn overridden() -> bool {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let xdg = xdg.or_else(|| home.as_ref().map(|h| h.join(".config")));
    let usual = [".terraformrc", ".tofurc"].map(|f| home.as_ref().map(|h| h.join(f)));
    ["TF_CLI_CONFIG_FILE", "TERRAFORM_CONFIG"]
        .iter()
        .map(|k| std::env::var_os(k).map(PathBuf::from))
        .chain(usual)
        .chain([xdg.map(|x| x.join("opentofu/tofurc"))])
        .flatten()
        .any(|f| std::fs::read_to_string(f).is_ok_and(|s| s.contains("dev_overrides")))
}
/// The one AWS provider that init installed, as <host>/hashicorp/aws and the file
fn installed(data: &Path) -> Option<(String, PathBuf)> {
    let list = |p: &Path| -> Vec<PathBuf> {
        let l = std::fs::read_dir(p).into_iter().flatten().flatten();
        l.map(|e| e.path()).collect()
    };
    let mut found = vec![];
    for host in list(&data.join("providers")) {
        let name = host.file_name()?.to_str()?.to_string();
        for platform in list(&host.join("hashicorp/aws"))
            .iter()
            .flat_map(|v| list(v))
        {
            found.extend(
                list(&platform)
                    .into_iter()
                    .filter(|f| {
                        f.file_name().is_some_and(|n| {
                            n.to_string_lossy().starts_with("terraform-provider-aws")
                        })
                    })
                    .map(|f| (format!("{name}/hashicorp/aws"), f)),
            );
        }
    }
    // After an upgrade the older one may still be there
    (found.len() == 1).then(|| found.remove(0))
}

/// Whether the configuration sets up the AWS provider at most once. One process can only have one setup: with a second one,
/// for another region or account, the last would count for both. False when that cannot be told. A module that has its own
/// setup counts as a second one, since the module can be called twice and the root has a setup even when it writes none
pub fn one_setup(root: &Path) -> bool {
    if std::env::var_os("TF_DATA_DIR").is_some() {
        return false;
    }
    let mut dirs = vec![root.to_path_buf()];
    if let Ok(s) = std::fs::read(root.join(".terraform/modules/modules.json")) {
        let Ok(v) = serde_json::from_slice::<Value>(&s) else {
            return false;
        };
        for m in v["Modules"].as_array().into_iter().flatten() {
            let Some(d) = m["Dir"].as_str() else {
                return false;
            };
            // The root is in the list too
            if m["Key"] == json!("") {
                continue;
            }
            dirs.push(root.join(d));
        }
    }
    let mut n = 0;
    for (i, d) in dirs.into_iter().enumerate() {
        let Ok(l) = std::fs::read_dir(&d) else {
            return false;
        };
        for p in l.flatten().map(|e| e.path()) {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            if [".tf.json", ".tofu", ".tofu.json"]
                .iter()
                .any(|x| name.ends_with(x))
            {
                return false;
            }
            if !name.ends_with(".tf") {
                continue;
            }
            let body = std::fs::read_to_string(&p)
                .ok()
                .and_then(|s| s.parse::<Body>().ok());
            match body.as_ref().and_then(setups) {
                Some(k) if i == 0 || k == 0 => n += k,
                _ => return false,
            }
        }
    }
    n <= 1
}
/// How many times a file sets up the AWS provider. None when it does so under another name or more than once
fn setups(body: &Body) -> Option<usize> {
    let mut n = 0;
    for b in body.blocks() {
        match b.ident.as_str() {
            "provider" if b.labels.first().is_some_and(|l| l.as_str() == "aws") => {
                if b.body.get_attribute("alias").is_some() {
                    return None;
                }
                n += 1;
            }
            "terraform" => {
                let needs = b.body.get_blocks("required_providers");
                for a in needs.flat_map(|r| r.body.attributes()) {
                    let source = match &a.value {
                        Expression::Object(o) => o
                            .iter()
                            .find(|(k, _)| match k {
                                ObjectKey::Ident(k) => k.as_str() == "source",
                                ObjectKey::Expression(k) => k.as_str() == Some("source"),
                            })
                            .and_then(|(_, v)| v.expr().as_str()),
                        _ => None,
                    };
                    if a.key.as_str() != "aws"
                        && source.is_some_and(|s| s.to_lowercase().ends_with("hashicorp/aws"))
                    {
                        return None;
                    }
                }
            }
            _ => {}
        }
    }
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printed_address() {
        let at = r#"{"Protocol":"grpc","ProtocolVersion":5,"Pid":1,"Test":true,"Addr":{"Network":"unix","String":"/tmp/p"}}"#;
        let line =
            format!("\tTF_REATTACH_PROVIDERS='{{\"registry.terraform.io/hashicorp/aws\":{at}}}'");
        let got: Value =
            serde_json::from_str(&address(&line, "registry.opentofu.org/hashicorp/aws").unwrap())
                .unwrap();
        assert_eq!(
            got["registry.opentofu.org/hashicorp/aws"]["Addr"]["String"],
            "/tmp/p"
        );
        assert_eq!(address("Provider started.", "x"), None);
    }
    #[test]
    fn number_of_setups() {
        let of = |s: &str| setups(&s.parse().unwrap());
        assert_eq!(of("resource \"aws_vpc\" \"v\" {}\n"), Some(0));
        assert_eq!(of("provider \"aws\" {\n  region = \"x\"\n}\n"), Some(1));
        assert_eq!(of("provider \"aws\" {\n  alias = \"b\"\n}\n"), None);
        let other = "terraform {\n  required_providers {\n    amazon = { source = \"hashicorp/aws\" }\n  }\n}\n";
        assert_eq!(of(other), None);
        assert_eq!(of(&other.replace("source", "\"source\"")), None);
        assert_eq!(of(&other.replace("amazon", "aws")), Some(0));
    }
    #[test]
    fn setup_in_a_module() {
        let dir = std::env::temp_dir().join(format!("tfpf-one-setup-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".terraform/modules")).unwrap();
        std::fs::create_dir_all(dir.join("m")).unwrap();
        let write = |f: &str, s: &str| std::fs::write(dir.join(f), s).unwrap();
        write(
            ".terraform/modules/modules.json",
            r#"{"Modules":[{"Key":"","Dir":"."},{"Key":"a","Dir":"m"},{"Key":"b","Dir":"m"}]}"#,
        );
        let setup = "provider \"aws\" {\n  region = var.region\n}\n";
        write("main.tf", setup);
        write("m/main.tf", "resource \"aws_vpc\" \"v\" {}\n");
        assert!(one_setup(&dir));
        // Called twice, so there are two of it
        write("main.tf", "");
        write("m/main.tf", setup);
        assert!(!one_setup(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
