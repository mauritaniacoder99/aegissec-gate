# v0.3 local qualification

The v0.3 label tracks this qualification method. The Rust package is 0.1.0.
The synthetic journal uses schema v2. Each summary has a schema version
and run ID. A source digest identifies listed bytes and cannot establish authorship.

## Evidence record

The [Garuda Linux results](qualification-garuda.md) describe the initial run,
a Chromium recheck and a full run from a clean source copy.
The [independent reader](evidence-v2.md)
can verify a new synthetic drill using its own export. Historical private
artifacts are excluded from this source distribution.

## Reproduce

Run from the project directory. The default qualification uses Rust 1.99.1 via rustup,
a populated locked Cargo cache, Python with jsonschema, and local Linux process
tools. The SDK checks use an already installed MCP 1.23.3. Browser checks use
local renderers. Chromium's keyboard and viewport runner needs Node. No
dependency installation or elevated privileges are part of the command.

```sh
python3 scripts/qualify_local.py
python3 scripts/qualify_local.py --operator-only
```

The command prints its fresh private output directory before work starts.
Exit 0 means all required checks passed, exit 1 means at least one failed,
and exit 3 means required checks were blocked or not run without another failure.
It retains partial results and child output. Builds and tests have a 240 second
bound per command. Each benchmark run has a 180 second bound. The operator
driver bounds requests and waits at five seconds and reaps only its own children.
Supported host reruns may use `--output .local/NEW_NAME` with an unused path.

## Evidence boundaries

The six-case synthetic drill still uses two in-process reopens and two
simulated reconnects. The separate fixture host recovery check launches two
owned OS processes per run. It checks clean and interrupted fixture recovery
with the original durable state and separate stdio pipes. It verifies the
generation before release, checks A's withheld attempts and matches receiver
operations against the stored decision order. Live socket behavior has a separate check.

The live operator run uses `serve --stdio` and is a distinct single-scope
profile. The mixed harness verifies B separately. The stop and interrupted
runs test process lifecycle and state ownership. Machine power loss remains
unqualified. A freeze governs new starts. It allows previously started
work to complete. The uncertain-delivery test checks that replay remains blocked
after the receiver records an arrival and before the guard commits its receipt.

## Timing boundaries

Pure evaluation measures the decision function. Durable admission begins before
invocation and ends at entry to the measured receiver, after the admission
snapshot and directory synchronization. Receiver persistence measures the
receiver call, including its write and file synchronization. Receipt persistence
measures the second snapshot commit. Local end-to-end ends when invocation
returns. Freeze acknowledgement measures the synchronous containment call.

Diagnostic samples use a monotonic clock. Serialization, write, file sync,
replacement and directory sync are nested inside the respective admission or
receipt commit. The first value in each snapshot-stage array belongs to the
admission and the second to the receipt. Receiver write and sync are nested
inside receiver persistence. Benchmark ownership is acquired once before the
workload, so per-operation ownership wait is inapplicable. The owner-lock probe
in the storage path measures the attempted acquisition if diagnostic collection
is active. Directory open is included in its synchronization interval. The
empty diagnostic probe estimates measurement overhead separately. Diagnostic
samples never enter the acceptance statistic.

The retained release workload has one client, 20 warm-up operations and 100
measured samples per path per run. Samples are timed in nanoseconds and checked
with nearest-rank percentiles. Each run initializes fresh state on the same
volume. The snapshot implementation remains unchanged. The separate
storage probe measures individual I/O patterns without substituting their
timings for admission measurements.

## Rerunning the qualification scripts from a deep checkout

The qualification scripts use Python 3.11 or newer with assertions enabled.
The Linux driver resolves the executable before entering each new private case
directory. Both processes and all admin calls use the same relative state path.
Only the pathname passed to the socket APIs gets shorter. The evidence and
state stay on the selected filesystem. The SDK round trip likewise uses its
private temporary directory as the working directory for both endpoints.
The Rust CLI still requires a short pathname for manual live socket calls.

Run the harness tests and then check the actual operator with the existing
release binary. The first command only tests Python logic.

```sh
python3 scripts/test_qualification.py -v
python3 scripts/qualify_local.py --operator-only
```

Inspect the new operator/result.json. Require PASS for both clean and
interrupted runs, generation 1 on recovery, no new frozen handoffs, and
only before and after in each receiver list. A blocked listener is not a pass.
The default full run still selects Rust 1.99.1 with rustup. For a separate
host measurement with a distribution-managed Cargo and rustc, use
`python3 scripts/qualify_local.py --system-toolchain`. Record the selected
toolchain and version with the results. This option does not change the
release packaging scripts, qualification targets, or the Rust implementation.

The full run now cross-checks the recorded read benchmark after measurement.
For existing results named result-N.json with run-N/ directories (N = 1, 2, 3),
run `python3 scripts/check_bench_runs.py DIRECTORY`. It reads the three
summaries, samples, state snapshots and receiver ledgers without modifying
them. Exit 0 means consistent records and all admission p95 values below
20 ms. Exit 1 means consistent records with a missed timing target. Exit 2
means the results could not be verified. The checks include warm-ups for
arrival and control counts and exclude them for the timing percentiles.
These local records are unsigned. The snapshots and ledgers have no unique
benchmark run ID, so agreement cannot establish provenance.

## Targeted report and storage recheck

Run from the project root with a saved local qualification directory. This is
a fresh diagnostic run. It neither edits nor reclassifies the old summary.

```sh
python3 scripts/recheck_local.py .local/NAME_OF_PREVIOUS_RUN
```

Use `--browser-only` or `--storage-only` to select one check. The default runs
both and saves a separate `recheck.json` under a fresh private output directory.
The process exits 0 when the requested browser check passes and any requested
storage probe completes. This exit code does not qualify gate performance.

The Chromium check opens the actual saved report independently at 1280 and
375 CSS pixels. It focuses the last navigation link, uses Tab to reach the first
summary, verifies its initial closed state and sends one Enter press. It checks
the keydown, the resulting open state, visible body and identifier bounds. It
never clicks the summary or sets the open attribute. A native activation may
produce a click event in the trace. Firefox screenshots are separate observations.

The Linux probe uses disposable regular files under the project's .local
directory. For each profile, it runs three rounds, each with 20 warm-ups
and 100 timed 4 KiB writes. Profiles rotate order, and each round reuses the
same random blocks across profiles. Times include the selected synchronous
write path. Creation of the initial file, pre-filling slots and verification
of final contents after close occur outside the timed region.

- snapshot writes a separate file, synchronizes it, replaces the old file
  and synchronizes the parent directory.
- append_fdatasync appends to an existing file and synchronizes the data.
- fixed_slot_fdatasync overwrites successive slots in an initialized file
  and synchronizes the data.

These paths do different work. They do not implement equivalent recovery
protocols. Readback after close does not test sudden power loss. The probe
cannot certify an optimization or replace the three original non-diagnostic
Rust admission benchmarks. A promising result requires a separate design
review, recovery tests and a fresh full qualification with the actual gate.
