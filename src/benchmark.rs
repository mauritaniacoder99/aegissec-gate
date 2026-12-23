use crate::{
    Acknowledgement, Action, Arrival, EXAMPLE, Facts, Gate, Label, Ledger, Policy, Profile,
    Receiver, Result, decide,
};
use serde_json::{Value, json};
use std::{
    fs::File,
    hint::black_box,
    path::Path,
    sync::{Arc, Mutex},
    time::Instant,
};

struct MeasuredLedger {
    ledger: Ledger,
    timing: Arc<Mutex<(Instant, u64)>>,
}
impl Receiver for MeasuredLedger {
    fn start(&mut self, arrival: &Arrival) -> Result<Acknowledgement> {
        let mut sample = self.timing.lock().map_err(|_| "benchmark lock")?;
        sample.1 = nanos(sample.0);
        self.ledger.start(arrival)
    }
}
fn nanos(start: Instant) -> u64 {
    start.elapsed().as_nanos().try_into().unwrap_or(u64::MAX)
}
fn metrics(mut samples: Vec<u64>) -> Value {
    samples.sort_unstable();
    let percentile = |p: usize| samples[(p * samples.len()).div_ceil(100) - 1];
    let mean = samples.iter().map(|n| *n as f64).sum::<f64>() / samples.len() as f64;
    json!({"samples":samples.len(),"p50_ns":percentile(50),"p95_ns":percentile(95),
        "p99_ns":percentile(99),"throughput_per_s_estimate":1e9/mean.max(1.)})
}
pub fn run(dir: &Path) -> Result<Value> {
    run_mode(dir, false)
}

pub fn run_mode(dir: &Path, diagnostic: bool) -> Result<Value> {
    if cfg!(debug_assertions) {
        return Err("benchmark requires a release build".into());
    }
    std::fs::create_dir(dir)?;
    let policy = Policy::parse(EXAMPLE.as_bytes())?;
    let timing = Arc::new(Mutex::new((Instant::now(), 0)));
    let receiver = MeasuredLedger {
        ledger: Ledger::create(&dir.join("receiver.jsonl"))?,
        timing: Arc::clone(&timing),
    };
    let mut gate = Gate::bootstrap(&dir.join("gate"), policy.clone(), receiver)?;
    let facts = Facts {
        frozen: false,
        permitted: true,
        label: Label::Public,
        root_spent: 0,
        zone_spent: 0,
        reviewed: false,
    };
    let mut pure = Vec::new();
    for index in 0..11000 {
        let start = Instant::now();
        black_box(decide(
            black_box(&policy),
            black_box(Some(Action::Read)),
            black_box(facts),
        ));
        if index >= 1000 {
            pure.push(nanos(start));
        }
    }
    let mut raw = Vec::with_capacity(120);
    let mut instrumentation_probe = Vec::new();
    if diagnostic {
        for _ in 0..1000 {
            crate::timing::begin();
            let start = Instant::now();
            crate::timing::measure("empty_probe", || black_box(()));
            instrumentation_probe.push(nanos(start));
            crate::timing::finish();
        }
    }
    let (mut durable, mut local, mut freeze) = (Vec::new(), Vec::new(), Vec::new());
    for index in 0..120 {
        if diagnostic {
            crate::timing::begin();
        }
        let start = Instant::now();
        timing.lock().map_err(|_| "benchmark lock")?.0 = start;
        gate.invoke(
            Profile::Parent,
            &format!("read{index}"),
            Some(Action::Read),
            Some(index),
        )?;
        let elapsed = nanos(start);
        let stages = if diagnostic {
            Some(crate::timing::finish())
        } else {
            None
        };
        let admission = timing.lock().map_err(|_| "benchmark lock")?.1;
        if index >= 20 {
            local.push(elapsed);
            durable.push(admission);
        }
        let start = Instant::now();
        gate.contain("A", true)?;
        let frozen = nanos(start);
        if index >= 20 {
            freeze.push(frozen);
        }
        raw.push(
            json!({"sample":index+1,"warmup":index<20,"admission_ns":admission,
            "end_to_end_ns":elapsed,"freeze_ns":frozen,"stages_ns":stages}),
        );
        gate.contain("A", false)?;
    }
    let run = format!(
        "b-{:x}-{:x}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    );
    serde_json::to_writer(
        File::create_new(dir.join("samples.json"))?,
        &json!({
            "schema":1,"run":run,"diagnostic":diagnostic,"unit":"ns","operations":raw,"pure_ns":pure,
            "instrumentation_empty_probe_ns":instrumentation_probe,
        }),
    )?;
    let rss = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM:"))
                .and_then(|line| line.split_ascii_whitespace().nth(1))
                .and_then(|v| v.parse::<u64>().ok())
        });
    Ok(
        json!({"schema":1,"run":run,"diagnostic":diagnostic,"completed_operations":120,"failed_operations":0,"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"concurrency":1,
        "dataset":"120 read markers, 120 scoped freezes, 120 releases",
        "durability":"synced snapshot+directory and synced receiver ledger",
        "warmup":{"pure":1000,"durable":20},"peak_rss_kib":rss,"pure":metrics(pure),
        "durable_admission":metrics(durable),"end_to_end":metrics(local),
        "freeze_acknowledgement":metrics(freeze),"queue_drain":"not_applicable_no_application_queue"}),
    )
}
