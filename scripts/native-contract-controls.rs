//! MSVC adapter contracts and two isolated negative controls. No dependencies.
//! Compile with `rustc --edition=2024 scripts/native-contract-controls.rs`.
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Receipt {
    name: &'static str,
    outcome: &'static str,
    exit_code: i32,
    expected: &'static str,
}

fn json(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch < ' ' => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn copy_tree(source: &Path, destination: &Path) -> Result<()> {
    fs::create_dir(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = destination.join(entry.file_name());
        if kind.is_symlink() {
            return Err("native validation source must not contain symbolic links".into());
        } else if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn replace_once(source: &str, old: &str, new: &str) -> Result<String> {
    if source.matches(old).count() != 1 {
        return Err(format!("mutation anchor is absent or ambiguous: {old}").into());
    }
    Ok(source.replacen(old, new, 1))
}

fn execute(
    command: &mut Command,
    output: &Path,
    name: &str,
    timeout: Duration,
) -> Result<(ExitStatus, String, String)> {
    let display = format!("{command:?}\n");
    fs::write(output.join(format!("{name}.command.txt")), display)?;
    let stdout_path = output.join(format!("{name}.stdout.txt"));
    let stderr_path = output.join(format!("{name}.stderr.txt"));
    let mut child = command
        .stdin(Stdio::null())
        .stdout(fs::File::create(&stdout_path)?)
        .stderr(fs::File::create(&stderr_path)?)
        .spawn()?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            return Err(format!("{name} timed out; a timeout is not a detected mutation").into());
        }
        thread::sleep(Duration::from_millis(25));
    };
    Ok((
        status,
        String::from_utf8_lossy(&fs::read(stdout_path)?).into_owned(),
        String::from_utf8_lossy(&fs::read(stderr_path)?).into_owned(),
    ))
}

fn compile(stage: &Path, output: &Path, name: &str) -> Result<PathBuf> {
    let executable = stage.join("adapter_contract.exe");
    let mut command = Command::new("cl.exe");
    command.current_dir(stage).args([
        "/nologo",
        "/std:c++20",
        "/EHsc",
        "/MT",
        "/W4",
        "/WX",
        "/analyze",
        "/permissive-",
        "/utf-8",
        "/DUNICODE",
        "/D_UNICODE",
        "/DNOMINMAX",
        "/DWIN32_LEAN_AND_MEAN",
        "/external:W0",
    ]);
    command
        .arg(format!(
            "/external:I{}",
            stage.join("native/vendor").display()
        ))
        .arg(format!("/I{}", stage.join("native").display()))
        .arg(stage.join("native/tests/adapter_contract.cpp"))
        .arg(format!("/Fe:{}", executable.display()))
        .args(["user32.lib", "comctl32.lib", "gdi32.lib", "msimg32.lib", "kernel32.lib"]);
    let (status, stdout, stderr) = execute(
        &mut command,
        output,
        &format!("{name}-build"),
        Duration::from_secs(90),
    )?;
    if !status.success() {
        return Err(format!("{name}: MSVC /analyze compilation failed ({status}); not a mutation kill\n{stdout}\n{stderr}").into());
    }
    if !executable.is_file() {
        return Err(format!("{name}: compiler produced no contract executable").into());
    }
    Ok(executable)
}

fn validate(
    repository: &Path,
    work: &Path,
    output: &Path,
    receipts: &mut Vec<Receipt>,
) -> Result<()> {
    let original = fs::read_to_string(repository.join("native/plugin.cpp"))?;
    // Work is a fresh disposable directory. Never patch the checkout used to
    // build/package the real DLL, even on failure or interrupted control runs.
    fs::create_dir(work)?;
    let baseline = work.join("baseline");
    fs::create_dir(&baseline)?;
    copy_tree(&repository.join("native"), &baseline.join("native"))?;
    let executable = compile(&baseline, output, "baseline")?;
    let (status, stdout, stderr) = execute(
        Command::new(executable).current_dir(&baseline),
        output,
        "baseline-run",
        Duration::from_secs(15),
    )?;
    if !status.success()
        || !stdout.contains("CONTRACT_PASS: abi")
        || !stdout.contains("CONTRACT_PASS: lifetime")
    {
        return Err(
            format!("baseline native contracts failed ({status})\n{stdout}\n{stderr}").into(),
        );
    }
    receipts.push(Receipt {
        name: "baseline",
        outcome: "passed",
        exit_code: 0,
        expected: "abi and lifetime contracts",
    });

    let controls = [
        (
            "shared-reader-buffer",
            "lifetime",
            "thread_local WbSnapshot result{};",
            "static WbSnapshot result{};",
            "CONTRACT_FAIL: thread-local snapshot preserves a caller's borrowed pointer",
        ),
        (
            "unchecked-snapshot-abi",
            "abi",
            "result.abi_version != WB_ABI_VERSION || result.slot_count != WB_SLOT_COUNT",
            "false",
            "CONTRACT_FAIL: invalid ABI snapshot is not exposed to the host",
        ),
    ];
    for (name, case, old, replacement, expected) in controls {
        let stage = work.join(name);
        fs::create_dir(&stage)?;
        copy_tree(&repository.join("native"), &stage.join("native"))?;
        let mutated = replace_once(&original, old, replacement)?;
        fs::write(stage.join("native/plugin.cpp"), mutated)?;
        let executable = compile(&stage, output, name)?;
        let (status, stdout, stderr) = execute(
            Command::new(executable).current_dir(&stage).arg(case),
            output,
            &format!("{name}-run"),
            Duration::from_secs(15),
        )?;
        // A compiler failure, crash, unrelated assertion or lost executable
        // cannot be counted as evidence that the intended regression was caught.
        if status.code() != Some(10) || !stderr.lines().any(|line| line.trim_end() == expected) {
            return Err(format!(
                "{name}: expected contract failure was not observed ({status})\n{stdout}\n{stderr}"
            )
            .into());
        }
        receipts.push(Receipt {
            name,
            outcome: "detected",
            exit_code: 10,
            expected,
        });
    }
    if fs::read_to_string(repository.join("native/plugin.cpp"))? != original {
        return Err("production source changed during isolated negative controls".into());
    }
    Ok(())
}

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 3 {
        eprintln!(
            "usage: native-contract-controls REPOSITORY FRESH_WORK_DIRECTORY EVIDENCE_DIRECTORY"
        );
        process::exit(2);
    }
    let repository = PathBuf::from(&args[0]);
    let work = PathBuf::from(&args[1]);
    let output = PathBuf::from(&args[2]);
    if let Err(error) = fs::create_dir_all(&output) {
        eprintln!("cannot create native evidence directory: {error}");
        process::exit(1);
    }
    let mut receipts = Vec::new();
    let result = validate(&repository, &work, &output, &mut receipts);
    let failure = result.as_ref().err().map(ToString::to_string);
    let controls = receipts
        .iter()
        .map(|receipt| {
            format!(
                "{{\"name\":{},\"outcome\":{},\"exit_code\":{},\"expected\":{}}}",
                json(receipt.name),
                json(receipt.outcome),
                receipt.exit_code,
                json(receipt.expected),
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let report = format!(
        "{{\"schema\":1,\"source_sha\":{},\"scope\":\"production C++ adapter with controlled C ABI fixtures\",\"production_dll_tested\":false,\"physical_hardware_tested\":false,\"receipts\":[{}],\"failure\":{}}}\n",
        json(&env::var("GITHUB_SHA").unwrap_or_default()),
        controls,
        failure
            .as_deref()
            .map(json)
            .unwrap_or_else(|| "null".to_owned()),
    );
    if let Err(error) = fs::write(output.join("native-contract-controls.json"), report) {
        eprintln!("cannot save native contract evidence: {error}");
        process::exit(1);
    }
    if let Some(error) = failure {
        eprintln!("{error}");
        process::exit(1);
    }
    println!("Native adapter contracts passed; both injected regressions were detected.");
}
