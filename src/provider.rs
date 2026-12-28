//! Runs as a Terraform provider. With data "preflight_check" in the configuration, it works on every terraform plan and apply.
//!
//! The data source is read in the middle of a plan, when the full result is not known yet. So it runs plan once more with the
//! arguments of the parent terraform (without locking the state or refreshing from AWS) and applies the rules to the result.
//! Findings are returned as errors, which stops both plan and apply before any resource is created.
use crate::{check, data::data, report::Finding, shared, terraform_json};
use anyhow::{Context, Result, bail};
use prost::Message;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    ffi::OsString,
    path::{Path, PathBuf},
    pin::Pin,
    process::Command,
    sync::Arc,
    task::{self, Poll},
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_rustls::{TlsAcceptor, rustls, server::TlsStream};
use tonic::{body::Body, server::NamedService};

const DATA_SOURCE: &str = "preflight_check";
const NESTED: &str = "TF_PREFLIGHT_NESTED";

/// Whether Terraform started this as a provider
pub fn requested() -> bool {
    std::env::var("TF_PLUGIN_MAGIC_COOKIE")
        .is_ok_and(|v| v == "d602bf8f470bc67ca7faa0386276bbdd4330efaf76d1a219cb4d6991ca9872b2")
}

// ---- The parts of Terraform plugin protocol 6 that are used here ----

#[derive(Clone, PartialEq, Message)]
struct Empty {}
#[derive(Clone, PartialEq, Message)]
struct DynamicValue {
    #[prost(bytes = "vec", tag = "1")]
    msgpack: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    json: Vec<u8>,
}
#[derive(Clone, PartialEq, Message)]
struct Diagnostic {
    #[prost(int32, tag = "1")]
    severity: i32,
    #[prost(string, tag = "2")]
    summary: String,
    #[prost(string, tag = "3")]
    detail: String,
}
#[derive(Clone, PartialEq, Message)]
struct Attribute {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(bytes = "vec", tag = "2")]
    ty: Vec<u8>,
    #[prost(string, tag = "3")]
    description: String,
    #[prost(bool, tag = "5")]
    optional: bool,
}
#[derive(Clone, PartialEq, Message)]
struct Block {
    #[prost(message, repeated, tag = "2")]
    attributes: Vec<Attribute>,
    #[prost(string, tag = "4")]
    description: String,
}
#[derive(Clone, PartialEq, Message)]
struct Schema {
    #[prost(message, optional, tag = "2")]
    block: Option<Block>,
}
#[derive(Clone, PartialEq, Message)]
struct Capabilities {
    #[prost(bool, tag = "2")]
    get_provider_schema_optional: bool,
}
#[derive(Clone, PartialEq, Message)]
struct Named {
    #[prost(string, tag = "1")]
    type_name: String,
}
#[derive(Clone, PartialEq, Message)]
struct Metadata {
    #[prost(message, optional, tag = "1")]
    capabilities: Option<Capabilities>,
    #[prost(message, repeated, tag = "3")]
    data_sources: Vec<Named>,
}
#[derive(Clone, PartialEq, Message)]
struct ProviderSchema {
    #[prost(message, optional, tag = "1")]
    provider: Option<Schema>,
    #[prost(map = "string, message", tag = "3")]
    data_sources: HashMap<String, Schema>,
    #[prost(message, optional, tag = "6")]
    capabilities: Option<Capabilities>,
}
/// The field number of diagnostics is 1 or 2, depending on the call
#[derive(Clone, PartialEq, Message)]
struct Diagnostics {
    #[prost(message, repeated, tag = "1")]
    diagnostics: Vec<Diagnostic>,
}
#[derive(Clone, PartialEq, Message)]
struct ReadRequest {
    #[prost(string, tag = "1")]
    type_name: String,
    #[prost(message, optional, tag = "2")]
    config: Option<DynamicValue>,
}
#[derive(Clone, PartialEq, Message)]
struct ReadResponse {
    #[prost(message, optional, tag = "1")]
    state: Option<DynamicValue>,
    #[prost(message, repeated, tag = "2")]
    diagnostics: Vec<Diagnostic>,
}

const ERROR: i32 = 1;
const WARNING: i32 = 2;

fn capabilities() -> Option<Capabilities> {
    Some(Capabilities {
        get_provider_schema_optional: true,
    })
}
fn schema() -> ProviderSchema {
    let attribute = |name: &str, ty: Value, description: &str| Attribute {
        name: name.into(),
        ty: ty.to_string().into_bytes(),
        description: description.into(),
        optional: true,
    };
    ProviderSchema {
        provider: Some(Schema {
            block: Some(Block::default()),
        }),
        data_sources: HashMap::from([(
            DATA_SOURCE.into(),
            Schema {
                block: Some(Block {
                    attributes: vec![
                        attribute("enforce", json!("bool"), "Set to false to get warnings instead of stopping the run."),
                        attribute("exclude", json!(["list", "string"]), "Rule ids to skip."),
                    ],
                    description: "Stops terraform plan and apply on settings that AWS would reject during apply.".into(),
                }),
            },
        )]),
        capabilities: capabilities(),
    }
}

// ---- The check ----

/// What the arguments of the parent terraform say
#[derive(Debug, PartialEq)]
enum Parent {
    /// Arguments to pass on to the inner plan
    Plan(Vec<OsString>),
    /// Nothing is created, as with destroy, so there is nothing to check
    Skip,
}
fn parent_args(args: &[OsString]) -> Parent {
    // Flags to pass on, which take a value
    const VALUE: [&str; 6] = ["var", "var-file", "target", "replace", "exclude", "state"];
    let mut it = args.iter().skip(1);
    let command = it
        .by_ref()
        .find(|a| !a.to_string_lossy().starts_with('-'))
        .map(|a| a.to_string_lossy().into_owned());
    if !matches!(command.as_deref(), Some("plan" | "apply")) {
        return Parent::Skip;
    }
    let mut out = vec![];
    while let Some(a) = it.next() {
        let s = a.to_string_lossy();
        let Some(flag) = s.strip_prefix("--").or(s.strip_prefix('-')) else {
            return Parent::Skip; // applying a saved plan, which was checked when it was made
        };
        let (name, inline) = match flag.split_once('=') {
            Some((n, _)) => (n, true),
            None => (flag, false),
        };
        match name {
            "destroy" | "refresh-only" if !flag.ends_with("=false") => return Parent::Skip,
            n if VALUE.contains(&n) => {
                out.push(a.clone());
                if !inline && let Some(v) = it.next() {
                    out.push(v.clone())
                }
            }
            // Do not take the value of any other flag for a saved plan
            "out"
            | "state-out"
            | "backup"
            | "lock-timeout"
            | "parallelism"
            | "generate-config-out"
            | "backend-config"
            | "target-file"
            | "exclude-file"
                if !inline =>
            {
                it.next();
            }
            _ => {}
        }
    }
    Parent::Plan(out)
}

/// A folder that only this user can read, and that is deleted at the end. A plan can hold secrets
struct Temp(PathBuf);
impl Temp {
    fn new() -> Result<Temp> {
        let dir = std::env::temp_dir().join(format!("tf-preflight-{}", std::process::id()));
        let mut b = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(&dir).with_context(|| dir.display().to_string())?;
        Ok(Temp(dir))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The state file on this machine that terraform is using. None when the state is kept elsewhere.
fn local_state(args: &[OsString]) -> Option<PathBuf> {
    let mut it = args.iter().map(|a| a.to_string_lossy());
    let mut given = None;
    while let Some(a) = it.next() {
        let a = a.trim_start_matches('-');
        if a == "state" {
            given = it.next().map(|v| v.into_owned());
        } else if let Some(v) = a.strip_prefix("state=") {
            given = Some(v.to_string());
        }
    }
    if let Some(g) = given {
        return Some(g.into());
    }
    let data = PathBuf::from(std::env::var_os("TF_DATA_DIR").unwrap_or(".terraform".into()));
    let backend: Value = std::fs::read(data.join("terraform.tfstate"))
        .ok()
        .and_then(|s| serde_json::from_slice(&s).ok())
        .map(|v: Value| v["backend"].clone())
        .unwrap_or_default();
    if !backend.is_null() && backend["type"] != "local" {
        return None;
    }
    let config = |k: &str, default: &str| {
        let v = backend["config"][k].as_str().filter(|s| !s.is_empty());
        PathBuf::from(v.unwrap_or(default))
    };
    let workspace = std::env::var("TF_WORKSPACE")
        .or_else(|_| std::fs::read_to_string(data.join("environment")))
        .unwrap_or_default();
    Some(match workspace.trim() {
        "" | "default" => config("path", "terraform.tfstate"),
        w => config("workspace_dir", "terraform.tfstate.d")
            .join(w)
            .join("terraform.tfstate"),
    })
}
/// On Windows nobody else can read the state file while terraform holds its lock. A memory map can, so make a copy that
/// way. A state that does not exist yet has no copy either, and terraform takes that as an empty one.
fn copy_state(from: &Path, to: &Path) -> Result<()> {
    let Ok(f) = std::fs::File::open(from) else {
        return Ok(());
    };
    if f.metadata()?.len() > 0 {
        // SAFETY: terraform does not write to the state while it makes a plan
        let map = unsafe { memmap2::Mmap::map(&f) }.context("could not read the state file")?;
        std::fs::write(to, &map[..])?;
    }
    Ok(())
}

/// None when there is nothing to check
fn plan_again() -> Result<Option<Value>> {
    let mut sys = System::new()?;
    let kind = ProcessRefreshKind::nothing()
        .with_cmd(UpdateKind::Always)
        .with_exe(UpdateKind::Always);
    let me = sysinfo::get_current_pid().map_err(anyhow::Error::msg)?;
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[me]), true, kind);
    let pid = sys
        .process(me)
        .and_then(|p| p.parent())
        .context("could not find the terraform process")?;
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, kind);
    let parent = sys
        .process(pid)
        .context("could not find the terraform process")?;
    let exe = parent
        .exe()
        .context("could not find the terraform executable")?;
    let args = match parent_args(parent.cmd()) {
        Parent::Plan(a) => a,
        Parent::Skip => return Ok(None),
    };
    let tmp = Temp::new()?;
    let file = tmp.0.join("plan");
    let mut given = vec![];
    // When the parent is apply, also pass on the variables given to apply through the environment
    if parent.cmd().iter().any(|a| a == "apply")
        && let Some(v) = std::env::var_os("TF_CLI_ARGS_apply")
    {
        let apply: Vec<OsString> = ["terraform", "apply"].map(OsString::from).into();
        let words = v
            .to_string_lossy()
            .split_whitespace()
            .map(OsString::from)
            .collect::<Vec<_>>();
        if let Parent::Plan(a) = parent_args(&[apply, words].concat()) {
            given = a;
        }
    }
    given.extend(args.iter().cloned());
    if cfg!(windows)
        && let Some(state) = local_state(&args)
    {
        let copy = tmp.0.join("state");
        copy_state(&state, &copy)?;
        given.push(format!("-state={}", copy.display()).into());
    }
    let plan = |aws: Option<&str>| {
        let mut c = terraform(exe);
        if let Some(a) = aws {
            c.env(shared::VAR, a);
        }
        c.arg("plan")
            .args(&given)
            .args([
                "-input=false",
                "-lock=false",
                "-refresh=false",
                "-no-color",
                "-detailed-exitcode",
            ])
            .arg(format!("-out={}", file.display()))
            .output()
            .context("could not run terraform plan")
    };
    let mut aws = shared::Aws::start(&tmp.0, terraform);
    let one = aws.is_some() && shared::one_setup(Path::new("."));
    if one && aws.as_mut().is_some_and(|a| a.address().is_none()) {
        aws = None;
    }
    let mut r = plan(aws.as_mut().filter(|_| one).and_then(|a| a.address()))?;
    if one && aws.is_some() && !matches!(r.status.code(), Some(0 | 2)) {
        aws = None;
        r = plan(None)?;
    }
    // No changes, so there is nothing that could fail
    if r.status.code() == Some(0) {
        return Ok(None);
    }
    if r.status.code() != Some(2) {
        let text = String::from_utf8_lossy(&r.stderr).into_owned();
        if text.contains("No value for required variable") {
            bail!(
                "A variable was typed in at the prompt, and it cannot be read from here. \
                 Pass it with -var, a .tfvars file or TF_VAR_<name>."
            );
        }
        // The parent's plan shows the same error in full
        let first = text
            .lines()
            .find(|l| l.starts_with("Error"))
            .unwrap_or("no message")
            .to_string();
        bail!("terraform plan failed when it was run again for the check:\n{first}");
    }
    // Here only the schemas are needed, so it does not matter how the provider is set up
    if let Some(a) = aws.as_mut().and_then(|a| a.address()) {
        let mut c = terraform(exe);
        c.env(shared::VAR, a);
        if let Ok(v) = terraform_json(c, Path::new("."), &file) {
            return Ok(Some(v));
        }
    }
    terraform_json(terraform(exe), Path::new("."), &file).map(Some)
}
fn terraform(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.env(NESTED, "1").env("TF_IN_AUTOMATION", "1");
    for k in [
        "TF_PLUGIN_MAGIC_COOKIE",
        "PLUGIN_CLIENT_CERT",
        "PLUGIN_PROTOCOL_VERSIONS",
        "TF_LOG",
    ] {
        c.env_remove(k);
    }
    c
}

fn diagnostic(f: &Finding) -> Diagnostic {
    let mut detail = String::new();
    if f.line > 0 {
        detail += &format!("{} line {}:\n", f.file, f.line);
        if let Some(code) = std::fs::read_to_string(&f.file)
            .ok()
            .and_then(|s| s.lines().nth(f.line - 1).map(|l| l.trim().to_string()))
        {
            detail += &format!("  {:>4}: {code}\n", f.line);
        }
        detail += "\n";
    }
    if !f.fix.is_empty() {
        detail += &format!("Fix: {}\n", f.fix);
    }
    detail += &format!("Rule: {}\n", f.rule);
    // A module that was downloaded cannot be edited. Terraform does not wrap indented lines.
    detail += &if f.line == 0 || f.file.starts_with(".terraform/") {
        "To skip it, add the rule to exclude.".into()
    } else {
        format!(
            "To skip it, put this on the line above:\n    # tfpf:ignore {}",
            f.rule
        )
    };
    let what = format!("{}: {}", f.address, f.message);
    let (summary, detail) = match f.loss() {
        Some(l) => (l, format!("{what}\n\n{detail}")),
        None => (what, detail),
    };
    Diagnostic {
        severity: if f.error { ERROR } else { WARNING },
        summary,
        detail,
    }
}

fn read(config: &Value) -> Vec<Diagnostic> {
    if std::env::var_os(NESTED).is_some() {
        return vec![];
    }
    let exclude: BTreeSet<String> = config["exclude"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(String::from))
        .collect();
    let unknown: Vec<_> = exclude
        .iter()
        .filter(|x| !data().rules.iter().any(|r| r["id"] == json!(x)))
        .cloned()
        .collect();
    if !unknown.is_empty() {
        return vec![Diagnostic {
            severity: ERROR,
            summary: format!("Unknown rule in exclude: {}", unknown.join(", ")),
            detail: String::new(),
        }];
    }
    let warn = config["enforce"] == json!(false);
    let run = || -> Result<Vec<Diagnostic>> {
        // The plan takes seconds, so this is ready when it is done
        let _ = std::thread::Builder::new().spawn(check::warm_up);
        let Some(plan) = plan_again()? else {
            return Ok(vec![]);
        };
        let rep = check::check(&plan, Path::new("."), &exclude, warn)?;
        Ok(rep
            .findings
            .iter()
            .filter(|f| !f.unsure)
            .map(diagnostic)
            .collect())
    };
    // A check that did not run must not look like one that passed, so this stops the run as well
    run().unwrap_or_else(|e| {
        vec![Diagnostic {
            severity: if warn { WARNING } else { ERROR },
            summary: "Not checked: tf-preflight could not check this configuration".into(),
            detail: format!(
                "{e:#}\n\nTo go on without the check, set enforce = false in data \"preflight_check\"."
            ),
        }]
    })
}

// ---- gRPC ----

#[derive(Clone)]
struct Service;
impl NamedService for Service {
    const NAME: &'static str = "tfplugin6.Provider";
}

async fn unary<Q, R, F>(req: http::Request<Body>, f: F) -> http::Response<Body>
where
    Q: Message + Default + Send + 'static,
    R: Message + Default + Send + 'static,
    F: FnOnce(Q) -> R + Send + 'static,
{
    struct H<F>(Option<F>);
    impl<Q, R, F> tonic::server::UnaryService<Q> for H<F>
    where
        Q: Send + 'static,
        R: Send + 'static,
        F: FnOnce(Q) -> R + Send + 'static,
    {
        type Response = R;
        type Future =
            Pin<Box<dyn Future<Output = Result<tonic::Response<R>, tonic::Status>> + Send>>;
        fn call(&mut self, r: tonic::Request<Q>) -> Self::Future {
            let f = self.0.take();
            Box::pin(async move {
                let f = f.ok_or_else(|| tonic::Status::internal("called twice"))?;
                tokio::task::spawn_blocking(move || f(r.into_inner()))
                    .await
                    .map(tonic::Response::new)
                    .map_err(|e| tonic::Status::internal(e.to_string()))
            })
        }
    }
    tonic::server::Grpc::new(tonic_prost::ProstCodec::<R, Q>::default())
        .unary(H(Some(f)), req)
        .await
}

impl tower_service::Service<http::Request<Body>> for Service {
    type Response = http::Response<Body>;
    type Error = std::convert::Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;
    fn poll_ready(&mut self, _: &mut task::Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }
    fn call(&mut self, req: http::Request<Body>) -> Self::Future {
        let method = req
            .uri()
            .path()
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string();
        Box::pin(async move {
            Ok(match method.as_str() {
                "GetMetadata" => {
                    unary(req, |_: Empty| Metadata {
                        capabilities: capabilities(),
                        data_sources: vec![Named {
                            type_name: DATA_SOURCE.into(),
                        }],
                    })
                    .await
                }
                "GetProviderSchema" => unary(req, |_: Empty| schema()).await,
                "ReadDataSource" => {
                    unary(req, |r: ReadRequest| {
                        let config: Value = r
                            .config
                            .as_ref()
                            .and_then(|c| rmp_serde::from_slice(&c.msgpack).ok())
                            .unwrap_or_default();
                        ReadResponse {
                            diagnostics: read(&config),
                            state: r.config,
                        }
                    })
                    .await
                }
                // Calls with nothing to check. An empty answer means "no problem"
                "GetResourceIdentitySchemas"
                | "ValidateProviderConfig"
                | "ValidateDataResourceConfig"
                | "ConfigureProvider"
                | "GetFunctions"
                | "StopProvider" => unary(req, |_: Empty| Diagnostics::default()).await,
                _ => tonic::Status::unimplemented(method).into_http(),
            })
        })
    }
}

/// What go-plugin calls to end the provider
#[derive(Clone)]
struct Controller;
impl NamedService for Controller {
    const NAME: &'static str = "plugin.GRPCController";
}
impl tower_service::Service<http::Request<Body>> for Controller {
    type Response = http::Response<Body>;
    type Error = std::convert::Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;
    fn poll_ready(&mut self, _: &mut task::Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }
    fn call(&mut self, _: http::Request<Body>) -> Self::Future {
        std::process::exit(0)
    }
}

struct Io(TlsStream<tokio::net::TcpStream>);
impl tonic::transport::server::Connected for Io {
    type ConnectInfo = ();
    fn connect_info(&self) {}
}
impl AsyncRead for Io {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut task::Context<'_>,
        b: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, b)
    }
}
impl AsyncWrite for Io {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut task::Context<'_>,
        b: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, b)
    }
    fn poll_flush(
        mut self: Pin<&mut Self>,
        cx: &mut task::Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }
    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        cx: &mut task::Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

/// Accepts only the certificate of the terraform that started this
#[derive(Debug)]
struct SameClient {
    cert: Vec<u8>,
    algorithms: rustls::crypto::WebPkiSupportedAlgorithms,
}
impl rustls::server::danger::ClientCertVerifier for SameClient {
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        end: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::server::danger::ClientCertVerified, rustls::Error> {
        if end.as_ref() == self.cert {
            Ok(rustls::server::danger::ClientCertVerified::assertion())
        } else {
            Err(rustls::Error::General("unknown client".into()))
        }
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &rustls::pki_types::CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.algorithms)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &rustls::pki_types::CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

#[tokio::main]
pub async fn serve() -> Result<()> {
    use base64::prelude::*;
    let client = std::env::var("PLUGIN_CLIENT_CERT").context("PLUGIN_CLIENT_CERT is not set")?;
    let der: String = client.lines().filter(|l| !l.starts_with("-----")).collect();
    let own = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let crypto = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = SameClient {
        cert: BASE64_STANDARD.decode(der)?,
        algorithms: crypto.signature_verification_algorithms,
    };
    let mut tls = rustls::ServerConfig::builder_with_provider(crypto)
        .with_safe_default_protocol_versions()?
        .with_client_cert_verifier(Arc::new(verifier))
        .with_single_cert(
            vec![own.cert.der().clone()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(own.signing_key.serialize_der()).into(),
        )?;
    tls.alpn_protocols = vec![b"h2".to_vec()];
    let acceptor = TlsAcceptor::from(Arc::new(tls));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    println!(
        "1|6|tcp|{}|grpc|{}",
        listener.local_addr()?,
        BASE64_STANDARD_NO_PAD.encode(own.cert.der())
    );
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            if let Ok(s) = acceptor.accept(s).await
                && tx.send(Ok::<_, std::io::Error>(Io(s))).await.is_err()
            {
                break;
            }
        }
    });
    tonic::transport::Server::builder()
        .add_service(Service)
        .add_service(Controller)
        .serve_with_incoming(Incoming(rx))
        .await?;
    Ok(())
}
struct Incoming(tokio::sync::mpsc::Receiver<std::io::Result<Io>>);
impl tokio_stream::Stream for Incoming {
    type Item = std::io::Result<Io>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut task::Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_of_the_parent() {
        let of = |s: &str| parent_args(&s.split(' ').map(OsString::from).collect::<Vec<_>>());
        let plan = |s: &str| {
            Parent::Plan(
                s.split(' ')
                    .filter(|x| !x.is_empty())
                    .map(OsString::from)
                    .collect(),
            )
        };
        assert_eq!(of("terraform plan"), plan(""));
        assert_eq!(
            of("terraform -chdir=x plan -var a=1 -var-file=p.tfvars -out f -target=aws_vpc.v"),
            plan("-var a=1 -var-file=p.tfvars -target=aws_vpc.v")
        );
        assert_eq!(
            of("terraform apply -auto-approve --var=a=1"),
            plan("--var=a=1")
        );
        for s in [
            "terraform apply saved.tfplan",
            "terraform plan -destroy",
            "terraform destroy",
            "terraform apply -refresh-only",
            "terraform import a b",
        ] {
            assert_eq!(of(s), Parent::Skip, "{s}");
        }
    }
}
