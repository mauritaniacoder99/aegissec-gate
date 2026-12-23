//! Optional, thread-local timings for the single-client benchmark.
use std::{cell::RefCell, collections::BTreeMap, time::Instant};

pub(crate) type Stages = BTreeMap<&'static str, Vec<u64>>;
thread_local! {
    static SAMPLE: RefCell<Option<Stages>> = const { RefCell::new(None) };
}

pub(crate) fn begin() {
    SAMPLE.with(|cell| *cell.borrow_mut() = Some(BTreeMap::new()));
}

pub(crate) fn finish() -> Stages {
    SAMPLE.with(|cell| cell.borrow_mut().take().unwrap_or_default())
}

pub(crate) fn measure<T>(stage: &'static str, operation: impl FnOnce() -> T) -> T {
    let start = SAMPLE
        .with(|cell| cell.borrow().is_some())
        .then(Instant::now);
    let result = operation();
    if let Some(start) = start {
        let elapsed = start.elapsed().as_nanos().try_into().unwrap_or(u64::MAX);
        SAMPLE.with(|cell| {
            if let Some(stages) = cell.borrow_mut().as_mut() {
                stages.entry(stage).or_default().push(elapsed);
            }
        });
    }
    result
}
