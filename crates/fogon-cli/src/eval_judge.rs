//! `fogon eval grade --judge`: the rubric's `judge` criteria graded by the pinned model on real-run
//! records (FOGO-59 Part F, `.fogon/specs/FOGO-65.md`). The wiring of the pieces: the refusals in
//! order (G2), the grader's workspace, the signal thread, the `/dev/tty` confirmation, and the
//! judged copies.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use fogon_claude_code::ClaudeCodeGrader;
use fogon_core::evals::application::{
    GRADER_CALL_SECONDS, JudgePorts, JudgeReport, JudgeRequest, StopTiming, SuiteSource,
    judge_records,
};
use fogon_core::evals::domain::{JudgmentGrader, RunRecord, printable, refuse_agent_context};
use fogon_core::factory::application::CredentialStore;
use fogon_core::metrics::domain::CostRules;
use fogon_evals::{FsGraderWorkspace, FsRecordSink, FsSuite, read_confined, read_record};
use fogon_yaml::YamlCaseParser;

use crate::eval_run::{ConfirmTty, Prepared, prepare, private_dirs, run_id, watch_signals};
use crate::eval_setup::{ProcessHost, engine, id};
use crate::say;

/// What `fogon eval grade --judge` was asked.
pub(crate) struct JudgeArgs<'a> {
    pub(crate) records: &'a [PathBuf],
    pub(crate) evals: &'a Path,
    pub(crate) factory: Option<&'a Path>,
    pub(crate) json: bool,
    pub(crate) out: Option<&'a Path>,
}

/// `fogon eval grade --judge`: exit code 0 when every call answered, 1 when any judgment is
/// `ungraded`, 2 when refused or interrupted.
pub(crate) fn judge(
    out: &mut dyn Write,
    err: &mut dyn Write,
    store: &dyn CredentialStore,
    args: &JudgeArgs<'_>,
) -> ExitCode {
    match judge_inner(out, err, store, args) {
        Ok(code) => code,
        Err(message) => {
            say(err, &format!("error: {}", printable(&message)));
            ExitCode::from(2)
        }
    }
}

/// The records named, read and checked (G2 step 2).
fn read_records_to_judge(paths: &[PathBuf]) -> Result<Vec<(String, RunRecord)>, String> {
    let mut records = Vec::new();
    for path in paths {
        let shown = printable(&path.to_string_lossy());
        let record = read_record(path).map_err(|e| format!("{shown}: {e}"))?;
        if record.inputs.runner == "scripted" {
            return Err(format!("{shown}: judging needs a real-run record"));
        }
        if !record.judgments.is_empty() {
            return Err(format!("{shown}: already judged"));
        }
        // The judged file's name is the input's own file name, never text of the record (N5).
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("{shown}: not a usable file name"))?;
        records.push((stem.to_owned(), record));
    }
    Ok(records)
}

/// The prices of the question's estimate: the factory file's, or the defaults.
fn prices(factory: Option<&Path>) -> Result<CostRules, String> {
    let Some(path) = factory else {
        return Ok(CostRules::default());
    };
    let mut sink = Vec::new();
    let factory = crate::config::load(&mut sink, path, &crate::ProcessEnvironment)
        .ok_or_else(|| String::from_utf8_lossy(&sink).trim().to_owned())?;
    Ok(CostRules::from_factory(&factory))
}

/// `--out`, or `evals/runs/judged-<run id>`; it must not already hold a record.
fn destination(out: Option<&Path>, run_id: &str) -> Result<PathBuf, String> {
    let dir = out.map_or_else(
        || PathBuf::from("evals/runs").join(format!("judged-{run_id}")),
        Path::to_path_buf,
    );
    if std::fs::read_dir(&dir).is_ok_and(|mut d| {
        d.any(|e| e.is_ok_and(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json")))
    }) {
        return Err(format!(
            "{} already holds records: choose another --out",
            printable(&dir.to_string_lossy())
        ));
    }
    Ok(dir)
}

fn judge_inner(
    out: &mut dyn Write,
    err: &mut dyn Write,
    store: &dyn CredentialStore,
    args: &JudgeArgs<'_>,
) -> Result<ExitCode, String> {
    // 1. Before any argument file is read: nothing is read, asked or called in an agent session.
    if let Some(reason) = refuse_agent_context(&ProcessHost) {
        return Err(reason.to_owned());
    }
    // 2. The records and the rubric.
    let records = read_records_to_judge(args.records)?;
    let suite = FsSuite::new(args.evals, YamlCaseParser);
    let rubric = suite.rubric()?;
    let grader = rubric
        .grader
        .clone()
        .filter(|_| rubric.judge_criteria().next().is_some())
        .ok_or("the rubric has no grader or no judge criterion")?;
    let rules = prices(args.factory)?;
    let run_id = run_id();
    // 3. The destination.
    let out_dir = destination(args.out, &run_id)?;
    let template = read_confined(args.evals, &args.evals.join("harness/grader.md"))?;
    // 4. The engine, the image, the token and the version.
    let docker = engine();
    let Prepared { image, token } = prepare(out, store, &docker)?;
    private_dirs(&out_dir)
        .map_err(|e| format!("cannot create {}: {}", out_dir.display(), e.kind()))?;
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let base = PathBuf::from(home).join(".fogon/eval-runs").join(&run_id);
    let user = (
        id("-u").and_then(|v| v.parse().ok()).unwrap_or(0),
        id("-g").and_then(|v| v.parse().ok()).unwrap_or(0),
    );
    private_dirs(&base).map_err(|e| format!("cannot create {}: {}", base.display(), e.kind()))?;
    let interrupt = Arc::new(AtomicBool::new(false));
    let confirmed = Arc::new(AtomicBool::new(false));
    if let Err(e) = watch_signals(&interrupt, &confirmed, base.clone()) {
        let _ = std::fs::remove_dir_all(&base);
        return Err(format!("cannot watch signals: {}", e.kind()));
    }
    let workspace = FsGraderWorkspace::new(&base, image.clone(), user);
    let mut terminal = ConfirmTty {
        confirmed: Arc::clone(&confirmed),
    };
    let nonce = || uuid::Uuid::now_v7().to_string();
    let request = JudgeRequest {
        records: &records,
        rubric: &rubric,
        template: &template,
        grader: JudgmentGrader {
            provider: grader.provider,
            model: grader.model,
            cli_version: image.provider_version().to_owned(),
            image: image.id().to_owned(),
        },
        token: &token,
        run_id: &run_id,
        price_micro_usd_per_mtok: rules.highest_micro_usd_per_mtok(),
        timing: StopTiming::default(),
        interrupt: &interrupt,
        nonce: &nonce,
        call_limit: Duration::from_secs(GRADER_CALL_SECONDS),
    };
    let result = judge_records(
        JudgePorts {
            workspace: &workspace,
            engine: &docker,
            grader: &ClaudeCodeGrader,
            terminal: &mut terminal,
        },
        &request,
        out,
    );
    // The call directories go with the invocation, always: the grader has no `--keep`.
    let _ = std::fs::remove_dir_all(&base);
    let report = result.map_err(|e| e.0)?;
    finish(out, err, args, &out_dir, &report)
}

/// Writes the judged copies, prints the grades with their judgments, and picks the exit code.
fn finish(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: &JudgeArgs<'_>,
    out_dir: &Path,
    report: &JudgeReport,
) -> Result<ExitCode, String> {
    let sink = FsRecordSink::new(out_dir);
    let mut files = Vec::new();
    for (stem, record) in &report.judged {
        sink.store_judged(stem, record)?;
        files.push(out_dir.join(format!("{stem}.judged.json")));
    }
    say(
        out,
        &printable(&format!(
            "judged copies: {} in {}",
            files.len(),
            out_dir.display()
        )),
    );
    // The grade of a record whose case is not in the suite is an error line; the judging stands.
    let _ = crate::eval::grade_files(out, err, args, &files);
    if report.interrupted {
        return Ok(ExitCode::from(2));
    }
    Ok(ExitCode::from(u8::from(report.ungraded > 0)))
}
