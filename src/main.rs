use aegissec_gate::{EXAMPLE, Gate, Ledger, Policy, Profile, Result, drill, mcp, read_bounded};
use serde_json::{Value, json};
use std::{env, path::Path, sync::Mutex};

const HELP: &str = "AegisSec Gate — local synthetic demo\n\n  demo|drill DIRECTORY [--json]\n  policy validate FILE | policy diff BASE CANDIDATE CATALOG\n\
  simulate POLICY\n  init DIRECTORY\n  serve --stdio|--stdio-demo DIRECTORY\n  status DIRECTORY [--json] | coverage\n  freeze|release DIRECTORY A|B|all\n  review DIRECTORY SEQUENCE\n  evidence verify CASE_DIRECTORY | evidence render RUN_DIRECTORY OUTPUT_DIRECTORY\n  bench DIRECTORY [--diagnostic]\n  controls init|import|approve|deactivate|test PRIVATE_QUEUE [FILE_OR_DIGEST]\n\nExample: aegissec-gate drill ./synthetic-drill --json\nThe stdio endpoint is bound to the synthetic parent profile. Review requires an active local operator socket.\n";

fn open(dir: &Path) -> Result<Gate<Ledger>> {
    Gate::open(
        &dir.join("gate"),
        Policy::parse(EXAMPLE.as_bytes())?,
        Ledger::open(&dir.join("receiver.jsonl"))?,
    )
}

#[cfg(target_os = "linux")]
mod operator {
    use super::*;
    use std::{
        fs,
        io::{BufRead, BufReader, Read, Write},
        os::unix::{
            fs::{DirBuilderExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
        sync::Arc,
        time::Duration,
    };

    pub fn init(dir: &Path) -> Result<()> {
        fs::DirBuilder::new().mode(0o700).create(dir)?;
        Gate::bootstrap(
            &dir.join("gate"),
            Policy::parse(EXAMPLE.as_bytes())?,
            Ledger::create(&dir.join("receiver.jsonl"))?,
        )?;
        Ok(())
    }

    fn endpoint(dir: &Path) -> std::path::PathBuf {
        dir.join("operator.sock")
    }

    pub fn request(dir: &Path, command: &str) -> Result<Option<Value>> {
        let path = endpoint(dir);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        let mut client = match UnixStream::connect(path) {
            Ok(client) => client,
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                ) =>
            {
                return Ok(None);
            }
            Err(err) => return Err(err.into()),
        };
        client.set_read_timeout(Some(Duration::from_secs(3)))?;
        client.set_write_timeout(Some(Duration::from_secs(3)))?;
        writeln!(client, "{command}")?;
        let mut buf = Vec::new();
        BufReader::new(client)
            .take(16385)
            .read_until(b'\n', &mut buf)?;
        let response: Value = serde_json::from_slice(&buf)?;
        if response.get("error").is_some() {
            return Err("operator command rejected".into());
        }
        Ok(Some(response))
    }

    fn control(client: UnixStream, gate: &Mutex<Gate<Ledger>>) -> Result<()> {
        client.set_read_timeout(Some(Duration::from_secs(1)))?;
        client.set_write_timeout(Some(Duration::from_secs(1)))?;
        let mut buf = Vec::new();
        BufReader::new(&client)
            .take(129)
            .read_until(b'\n', &mut buf)?;
        let request = std::str::from_utf8(&buf)?;
        if !request.ends_with('\n') || buf.len() > 128 {
            return Err("operator frame limit".into());
        }
        let fields: Vec<_> = request.split_ascii_whitespace().collect();
        let response = {
            let mut gate = gate.lock().map_err(|_| "gate unavailable")?;
            match fields.as_slice() {
                ["status"] => Ok(gate.status()),
                ["freeze" | "release",scope] => gate.contain(scope,fields[0]=="freeze").map(|()|json!({"status":"OK","scope":scope,"generation":gate.status()["generation"]})),
                ["review",sequence] => sequence.parse::<usize>().map_err(Into::into).and_then(|seq|
                    gate.approve(seq,mcp::now().ok_or("clock unavailable")?)).map(|()|json!({"status":"OK"})),
                _ => Err("unknown command".into())
            }
        };
        let response =
            response.unwrap_or_else(|_| json!({"error":"operator command failed; inspect state"}));
        let mut stream = client;
        writeln!(stream, "{response}")?;
        Ok(())
    }

    pub fn serve(dir: &Path) -> Result<()> {
        if fs::symlink_metadata(dir)?.permissions().mode() & 0o077 != 0 {
            return Err("operator directory must have mode 0700".into());
        }
        let gate = Arc::new(Mutex::new(open(dir)?));
        let socket_path = endpoint(dir);
        if let Ok(meta) = fs::symlink_metadata(&socket_path) {
            use std::os::unix::fs::FileTypeExt;
            if !meta.file_type().is_socket() {
                return Err("invalid operator socket path".into());
            }
            fs::remove_file(&socket_path)?;
        }
        let listener = UnixListener::bind(&socket_path).inspect_err(|error| {
            if let Some(code) = error.raw_os_error() {
                eprintln!("Operator listener setup failed (OS error {code}).");
            }
        })?;
        let admin_gate = Arc::clone(&gate);
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let _ = control(client, &admin_gate);
            }
        });
        let result = mcp::serve(
            std::io::stdin().lock(),
            std::io::stdout().lock(),
            &gate,
            Profile::Parent,
        );
        fs::remove_file(socket_path)?;
        result
    }
}

#[cfg(not(target_os = "linux"))]
mod operator {
    use super::*;
    pub fn init(_: &Path) -> Result<()> {
        Err("protected operator socket unverified on this platform".into())
    }
    pub fn serve(_: &Path) -> Result<()> {
        Err("protected stdio mode unverified on this platform".into())
    }
    pub fn request(_: &Path, _: &str) -> Result<Option<Value>> {
        Ok(None)
    }
}

fn view(status: &Value) {
    println!(
        "Scope {} | Mode {} | Healthy {} | Policy {} | Generation {}",
        status["scope"],
        status["mode"],
        status["healthy"],
        status["policy_digest"],
        status["generation"]
    );
    for key in [
        "last_trusted_containment_change",
        "global_frozen",
        "zones",
        "withheld",
        "outstanding_reviews",
        "handoffs",
        "confirmed_effects",
        "unknown",
        "coverage",
    ] {
        println!("{key} {}", status[key]);
    }
}

fn run() -> Result<i32> {
    let mut json_output = false;
    let args: Vec<_> = env::args()
        .skip(1)
        .filter(|arg| {
            if arg == "--json" {
                json_output = true;
                false
            } else {
                arg != "--no-color"
            }
        })
        .collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] | ["--help" | "-h" | "help"] => print!("{HELP}"),
        ["demo" | "drill", dir] => {
            let result = drill::run(Path::new(dir))?;
            if json_output {
                println!("{result}");
            } else {
                println!("Synthetic drill | {} passing traces", result["passed"]);
                for case in result["cases"].as_array().ok_or("invalid result")? {
                    println!(
                        "{} receiver {} spent {}",
                        case["case"], case["received"], case["spent"]
                    );
                }
            }
            std::fs::write(
                Path::new(dir).join("summary.json"),
                serde_json::to_vec_pretty(&result)?,
            )?;
            drill::html(Path::new(dir), &result)?;
        }
        ["policy", "validate", path] => println!(
            "{}",
            json!({"digest":Policy::parse(&read_bounded(Path::new(path),16384)?)?.digest()})
        ),
        ["simulate", path] => {
            let policy = Policy::parse(&read_bounded(Path::new(path), 16384)?)?;
            println!("{}", aegissec_gate::simulation::simulate(&policy));
        }
        ["policy", "diff", base, candidate, catalog] => {
            let base = Policy::parse(&read_bounded(Path::new(base), 16384)?)?;
            let candidate = Policy::parse(&read_bounded(Path::new(candidate), 16384)?)?;
            let catalog = aegissec_gate::simulation::Catalog::load(Path::new(catalog))?;
            println!(
                "{}",
                aegissec_gate::simulation::compare(&base, &candidate, catalog)
            );
        }
        ["coverage"] => println!(
            "{}",
            json!({"schema":1,"registered":5,
            "routes":[{"id":"read","label":"ENFORCED"},{"id":"restricted","label":"ENFORCED"},
                {"id":"note","label":"ENFORCED"},{"id":"publish","label":"ENFORCED"},
                {"id":"release_marker","label":"ENFORCED","adapter":"host_only"}],
            "scope":"local synthetic integration","unknown_external_paths":"UNVERIFIED"})
        ),
        ["init", dir] => operator::init(Path::new(dir))?,
        ["serve", "--stdio", dir] => operator::serve(Path::new(dir))?,
        ["serve", "--stdio-demo", dir] => {
            let gate = Mutex::new(open(Path::new(dir))?);
            mcp::serve(
                std::io::stdin().lock(),
                std::io::stdout().lock(),
                &gate,
                Profile::Parent,
            )?;
        }
        ["status", dir] => {
            let dir = Path::new(dir);
            let status = match operator::request(dir, "status")? {
                Some(value) => value,
                None => open(dir)?.status(),
            };
            if json_output {
                println!("{status}");
            } else {
                view(&status);
            }
        }
        [
            command @ ("freeze" | "release"),
            dir,
            scope @ ("A" | "B" | "all"),
        ] => {
            let dir = Path::new(dir);
            let response = match operator::request(dir, &format!("{command} {scope}"))? {
                Some(value) => value,
                None => {
                    let mut gate = open(dir)?;
                    gate.contain(scope, *command == "freeze")?;
                    json!({"status":"OK","scope":scope,"generation":gate.status()["generation"]})
                }
            };
            println!("{response}");
        }
        ["review", dir, sequence] => {
            let seq = sequence.parse::<usize>()?;
            let response = operator::request(Path::new(dir), &format!("review {seq}"))?
                .ok_or("active operator socket required")?;
            println!("{response}");
        }
        ["bench", dir, "--diagnostic"] => println!(
            "{}",
            aegissec_gate::benchmark::run_mode(Path::new(dir), true)?
        ),
        ["bench", dir] => println!("{}", aegissec_gate::benchmark::run(Path::new(dir))?),
        ["evidence", "verify", dir] => {
            let (result, problem) = aegissec_gate::timeline::verify_directory(Path::new(dir))?;
            println!("{result}");
            if problem {
                return Ok(3);
            }
        }
        ["evidence", "render", source, destination] => {
            drill::render_export(Path::new(source), Path::new(destination))?;
        }
        ["controls", command, queue, tail @ ..] => {
            println!(
                "{}",
                aegissec_gate::controls::command(command, Path::new(queue), tail)?
            );
        }
        _ => return Err("unknown command or arguments; see --help".into()),
    }
    Ok(0)
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(_) => {
            eprintln!(
                "AegisSec Gate: command failed or state unavailable. No successful control acknowledgement. An audit or receipt gap is possible. See docs/runbook.md."
            );
            std::process::exit(2);
        }
    }
}
